//! `laravel extension`: install, list, upgrade, and remove extensions. Each installed extension
//! has a directory in `~/.laravel/extensions` holding its release archive's files, or the npm
//! package npm installed there, and an `installed.toml` that records the version.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, anyhow, bail, ensure};
use clap::{Parser, Subcommand};
use toml_edit::DocumentMut;

use super::{Extension, REGISTRY, Source};
use crate::node::PackageManager;
use crate::project::Project;
use crate::run::succeed;
use crate::style::{self, Colors, Tone};
use crate::{toolchain, update};

/// Install, list, upgrade, and remove extensions.
#[derive(Parser)]
#[command(name = "laravel extension", arg_required_else_help = true)]
struct Options {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Install an extension, or reinstall it at another version
    Install {
        /// The extension's name
        name: String,
        /// Install this version and keep it when upgrading
        #[arg(long, value_name = "VERSION")]
        pin: Option<String>,
    },
    /// List the extensions and the version of each that runs here
    List,
    /// Upgrade installed extensions to their latest versions
    Upgrade {
        /// Upgrade only this extension
        name: Option<String>,
    },
    /// Remove an installed extension
    Remove {
        /// The extension's name
        name: String,
    },
}

/// The version `laravel extension install` installed.
pub struct Installed {
    pub version: String,
    pub pinned: bool,
}

pub fn manage(args: impl IntoIterator<Item = OsString>) -> Result<ExitCode> {
    let options = match crate::parse::<Options>(args) {
        Ok(options) => options,
        Err(code) => return Ok(code),
    };
    match options.action {
        Action::Install { name, pin } => install(named(&name)?, pin.as_deref())?,
        Action::List => list()?,
        Action::Upgrade { name } => upgrade(name.as_deref())?,
        Action::Remove { name } => remove(named(&name)?)?,
    }
    Ok(ExitCode::SUCCESS)
}

fn named(name: &str) -> Result<&'static Extension> {
    super::find(name)
        .ok_or_else(|| anyhow!("`{name}` isn't an extension; run `laravel extension list` to see the extensions"))
}

/// The extension's directory in `~/.laravel/extensions`.
pub fn directory(extension: &Extension) -> Result<PathBuf> {
    Ok(std::env::home_dir()
        .context("couldn't find your home directory")?
        .join(".laravel/extensions")
        .join(extension.name))
}

pub fn installed(extension: &Extension) -> Result<Option<Installed>> {
    let path = directory(extension)?.join("installed.toml");
    let Ok(contents) = fs::read_to_string(&path) else {
        return Ok(None);
    };
    let document = contents
        .parse::<DocumentMut>()
        .with_context(|| format!("couldn't parse `{}`", path.display()))?;
    let version = document
        .get("version")
        .and_then(|version| version.as_str())
        .with_context(|| format!("`{}` has no version", path.display()))?;
    Ok(Some(Installed {
        version: version.to_owned(),
        pinned: document.get("pinned").and_then(|pinned| pinned.as_bool()) == Some(true),
    }))
}

/// Install the extension's latest version, or `pin` and keep it when upgrading.
pub fn install(extension: &Extension, pin: Option<&str>) -> Result<()> {
    let version = match pin {
        Some(version) => version.trim_start_matches('v').to_owned(),
        None => latest(extension)?,
    };
    if pin.is_none() && installed(extension)?.is_some_and(|installed| installed.version == version && !installed.pinned)
    {
        style::success(format!("{} {version} is already installed.", extension.title));
        return Ok(());
    }
    install_version(extension, &version, pin.is_some())
}

fn install_version(extension: &Extension, version: &str, pinned: bool) -> Result<()> {
    let title = extension.title;
    style::task(
        &format!("Installing {title} {version}..."),
        &format!("{title} {version} installed"),
        || {
            let directory = directory(extension)?;
            let parent = directory.parent().context("the extension has no parent directory")?;
            fs::create_dir_all(parent).with_context(|| format!("couldn't create `{}`", parent.display()))?;
            let staging = parent.join(format!(".{}-{}", extension.name, std::process::id()));
            let _ = fs::remove_dir_all(&staging);
            fs::create_dir(&staging).with_context(|| format!("couldn't create `{}`", staging.display()))?;
            let result = unpack(extension, version, pinned, &staging).and_then(|files| {
                // Move the installed copy aside rather than delete it, so a failure keeps it...
                let previous = staging.join("previous");
                if directory.exists() {
                    fs::rename(&directory, &previous)
                        .with_context(|| format!("couldn't replace `{}`", directory.display()))?;
                }
                fs::rename(&files, &directory)
                    .with_context(|| format!("couldn't create `{}`", directory.display()))
                    .inspect_err(|_| {
                        if previous.exists() {
                            let _ = fs::rename(&previous, &directory);
                        }
                    })
            });
            let _ = fs::remove_dir_all(&staging);
            result
        },
    )
}

/// Install `version` into `staging` with an `installed.toml`, returning the directory that holds
/// its files: from the release's archive, or with npm for a tool only its npm package ships.
fn unpack(extension: &Extension, version: &str, pinned: bool, staging: &Path) -> Result<PathBuf> {
    let mut document = DocumentMut::new();
    document["version"] = toml_edit::value(version);
    document["pinned"] = toml_edit::value(pinned);
    let files = match &extension.release {
        Some(release) => unpack_release(extension, release, version, staging, &mut document)?,
        None => unpack_node(extension, version, staging, &mut document)?,
    };
    fs::write(files.join("installed.toml"), document.to_string())?;
    Ok(files)
}

/// Install the extension's Node.js package at `version` into `staging` with the package manager
/// that's installed, which checks the package against the registry's integrity hash.
fn unpack_node(extension: &Extension, version: &str, staging: &Path, document: &mut DocumentMut) -> Result<PathBuf> {
    let package = extension
        .node
        .with_context(|| format!("{} has no release to install", extension.title))?;
    let manager = PackageManager::preferred()?;
    let files = staging.join("files");
    fs::create_dir(&files)?;
    // A project of its own, so the package manager installs here rather than in a project above...
    fs::write(files.join("package.json"), "{\n  \"private\": true\n}\n")?;
    if manager == PackageManager::Yarn {
        fs::write(files.join("yarn.lock"), "")?;
    }
    let registry = std::env::var("LARAVEL_CLI_NPM_REGISTRY").ok();
    let mut install = manager.add(&format!("{package}@{version}"), &files, registry.as_deref());
    succeed(
        &mut install,
        &format!("{} couldn't install `{package}@{version}`", manager.name()),
    )?;
    let program = extension.program;
    ensure!(
        extension.program_in(&crate::node::bin(&files)).is_some(),
        "`{package}` has no `{program}` program"
    );
    document["package"] = toml_edit::value(package);
    document["manager"] = toml_edit::value(manager.name());
    Ok(files)
}

/// Download the release's archive into `staging`, check it against the release's checksums, and
/// extract it.
fn unpack_release(
    extension: &Extension,
    release: &super::Release,
    version: &str,
    staging: &Path,
    document: &mut DocumentMut,
) -> Result<PathBuf> {
    let archive = release
        .archive
        .with_context(|| format!("{} isn't available for this platform", extension.title))?;
    let base = format!(
        "{}/releases/download/{}",
        update::github(release.repository),
        (release.tag)(version)
    );

    let file = staging.join(archive);
    toolchain::download(&format!("{base}/{archive}"), &file)?;
    let checksums = staging.join("checksums");
    toolchain::download(&format!("{base}/{}", (release.checksums)(archive)), &checksums)?;
    let checksums = fs::read_to_string(&checksums)?;
    // Lines in `sha256sum`'s format, or a bare hash in a file for one archive...
    let expected = checksums
        .lines()
        .find_map(|line| {
            let mut words = line.split_whitespace();
            let hash = words.next()?;
            words
                .next()
                .is_none_or(|name| name.trim_start_matches('*') == archive)
                .then(|| hash.to_ascii_lowercase())
        })
        .with_context(|| format!("{} {version} has no checksum for `{archive}`", extension.title))?;
    let sha256 = toolchain::sha256(&file)?;
    ensure!(
        sha256 == expected,
        "`{archive}` doesn't match its checksum, so it wasn't installed"
    );

    let files = staging.join("files");
    fs::create_dir(&files)?;
    succeed(
        Command::new("tar").arg("-xf").arg(&file).arg("-C").arg(&files),
        &format!("couldn't extract `{archive}`"),
    )?;
    let program = format!("{}{}", extension.program, std::env::consts::EXE_SUFFIX);
    // dist's archives hold their files in one directory named after the archive...
    let files = match fs::read_dir(&files)?
        .flatten()
        .map(|entry| entry.path())
        .collect::<Vec<_>>()[..]
    {
        [ref only] if only.is_dir() && !files.join(&program).is_file() => only.clone(),
        _ => files,
    };
    ensure!(files.join(&program).is_file(), "`{archive}` has no `{program}`");

    document["archive"] = toml_edit::value(archive);
    document["sha256"] = toml_edit::value(sha256);
    Ok(files)
}

/// The extension's latest version: its npm package's under `LARAVEL_CLI_NPM_REGISTRY`, which
/// defaults to npm's registry, or else its repository's latest release.
fn latest(extension: &Extension) -> Result<String> {
    let Some(package) = extension.node else {
        let release = extension.release.as_ref().context("the extension has no release")?;
        let repository = update::github(release.repository);
        let tag = update::latest_release(&repository, 30)?
            .with_context(|| format!("`{repository}` has no stable release yet"))?;
        return Ok(tag.trim_start_matches('v').to_owned());
    };
    let registry =
        std::env::var("LARAVEL_CLI_NPM_REGISTRY").unwrap_or_else(|_| "https://registry.npmjs.org".to_owned());
    let url = format!("{}/{package}/latest", registry.trim_end_matches('/'));
    let output = Command::new("curl")
        .args(["-fsSL", "--max-time", "30", &url])
        .output()
        .context("couldn't run `curl`")?;
    if !output.status.success() {
        bail!(
            "couldn't reach `{url}`\n{}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    serde_json::from_slice::<serde_json::Value>(&output.stdout)
        .ok()
        .and_then(|package| package["version"].as_str().map(str::to_owned))
        .with_context(|| format!("couldn't find {}'s latest version at `{url}`", extension.title))
}

/// Every extension, with the copy that runs in this directory and where it came from.
fn list() -> Result<()> {
    if REGISTRY.is_empty() {
        style::info("No extensions are available yet.");
        return Ok(());
    }
    let project = Project::find(&std::env::current_dir()?)?;
    let root = project.as_ref().map(Project::root);
    let mut rows = Vec::new();
    for extension in REGISTRY {
        let status = match extension.locate(root)? {
            Some(tool) => match tool.source {
                Source::Application { version, .. } => format!("{version}, the application's copy"),
                Source::Installed(Installed { version, pinned: true }) => format!("{version}, pinned"),
                Source::Installed(Installed { version, .. }) => version,
                Source::Local => format!("`{}`, from `{}`", tool.path.display(), extension.local_variable()),
                Source::Path => format!("`{}`", tool.path.display()),
            },
            None => "not installed".to_owned(),
        };
        rows.push((extension.name, status, extension.description));
    }

    let colors = Colors::stdout();
    let name_width = rows.iter().map(|(name, ..)| name.len()).max().unwrap_or_default();
    let status_width = rows.iter().map(|(_, status, _)| status.len()).max().unwrap_or_default();
    for (name, status, description) in rows {
        println!(
            "  {}{}  {status}{}  {description}",
            Tone::Accent.paint(name, colors),
            " ".repeat(name_width - name.len()),
            " ".repeat(status_width - status.len()),
        );
    }
    Ok(())
}

/// Upgrade `name`, or every installed extension, to its latest version, except pinned ones.
fn upgrade(name: Option<&str>) -> Result<()> {
    let extensions = match name {
        Some(name) => vec![named(name)?],
        None => REGISTRY.iter().collect(),
    };
    let mut any = false;
    for extension in extensions {
        let Some(installed) = installed(extension)? else {
            if name.is_some() {
                bail!(
                    "{} isn't installed; run `laravel extension install {}`",
                    extension.title,
                    extension.name
                );
            }
            continue;
        };
        any = true;
        if installed.pinned {
            style::info(format!(
                "{} is pinned to {}; run `laravel extension install {}` to upgrade it.",
                extension.title, installed.version, extension.name
            ));
            continue;
        }
        let latest = latest(extension)?;
        if latest == installed.version {
            style::success(format!("{} {latest} is the latest version.", extension.title));
        } else {
            install_version(extension, &latest, false)?;
        }
    }
    if !any {
        style::info("No extensions are installed.");
    }
    Ok(())
}

fn remove(extension: &Extension) -> Result<()> {
    let directory = directory(extension)?;
    if !directory.exists() {
        bail!("{} wasn't installed by `laravel extension install`", extension.title);
    }
    fs::remove_dir_all(&directory).with_context(|| format!("couldn't remove `{}`", directory.display()))?;
    style::success(format!("{} removed.", extension.title));
    Ok(())
}
