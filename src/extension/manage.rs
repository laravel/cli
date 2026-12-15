//! `laravel extension`: install, list, upgrade, and remove extensions. Each installed extension
//! has a directory in `~/.laravel/extensions` holding its Node.js package, which the first
//! installed of npm, pnpm, Bun, and Yarn installed there, and an `installed.toml` that records the
//! version.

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
    let options = match crate::args::parse::<Options>(args) {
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

/// The version `laravel extension install` installed, when its program is still there to run. A
/// record that's missing its program, or that doesn't parse, needs installing again.
fn intact(extension: &Extension) -> Result<Option<Installed>> {
    let Ok(Some(installed)) = installed(extension) else {
        return Ok(None);
    };
    Ok(extension.installed_program()?.map(|_| installed))
}

/// Install the extension's latest version, or `pin` and keep it when upgrading.
pub fn install(extension: &Extension, pin: Option<&str>) -> Result<()> {
    let version = match pin {
        Some(version) => version.trim_start_matches('v').to_owned(),
        None => latest(extension)?,
    };
    if pin.is_none() && intact(extension)?.is_some_and(|installed| installed.version == version && !installed.pinned) {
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
            recover(extension, &directory);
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

/// Clean up after installs that were interrupted, such as by Ctrl+C: each leaves its staging
/// directory, and one stopped between moving the installed copy aside and moving its replacement
/// into place leaves no copy, so the copy it moved aside goes back.
fn recover(extension: &Extension, directory: &Path) {
    let Some(parent) = directory.parent() else {
        return;
    };
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    let prefix = format!(".{}-", extension.name);
    for entry in entries.flatten() {
        let name = entry.file_name();
        let interrupted = name
            .to_str()
            .and_then(|name| name.strip_prefix(&prefix))
            .is_some_and(|pid| {
                !pid.is_empty()
                    && pid.bytes().all(|byte| byte.is_ascii_digit())
                    && pid != std::process::id().to_string()
            });
        if !interrupted {
            continue;
        }
        let previous = entry.path().join("previous");
        if !directory.exists() && previous.is_dir() {
            let _ = fs::rename(&previous, directory);
        }
        let _ = fs::remove_dir_all(entry.path());
    }
}

/// Install the extension's Node.js package at `version` into `staging` with an `installed.toml`,
/// returning the directory that holds its files. The package manager checks the package against
/// the registry's integrity hash.
fn unpack(extension: &Extension, version: &str, pinned: bool, staging: &Path) -> Result<PathBuf> {
    let package = extension.node;
    let manager = PackageManager::preferred()?;
    let files = staging.join("files");
    fs::create_dir(&files)?;
    // A project of its own, so the package manager installs here rather than in a project above...
    fs::write(files.join("package.json"), "{\n  \"private\": true\n}\n")?;
    if manager == PackageManager::Yarn {
        fs::write(files.join("yarn.lock"), "")?;
    }
    let mut install = manager.add(&format!("{package}@{version}"), &files, registry().as_deref());
    succeed(
        &mut install,
        &format!("{} couldn't install `{package}@{version}`", manager.name()),
    )?;
    let program = extension.program;
    ensure!(
        extension.program_in(&crate::node::bin(&files)).is_some(),
        "`{package}` has no `{program}` program"
    );
    let mut document = DocumentMut::new();
    document["version"] = toml_edit::value(version);
    document["pinned"] = toml_edit::value(pinned);
    document["package"] = toml_edit::value(package);
    document["manager"] = toml_edit::value(manager.name());
    fs::write(files.join("installed.toml"), document.to_string())?;
    Ok(files)
}

/// The npm registry `LARAVEL_CLI_NPM_REGISTRY` names, in place of npm's own.
fn registry() -> Option<String> {
    std::env::var("LARAVEL_CLI_NPM_REGISTRY")
        .ok()
        .filter(|registry| !registry.is_empty())
}

/// The latest version of the extension's npm package.
fn latest(extension: &Extension) -> Result<String> {
    let registry = registry().unwrap_or_else(|| "https://registry.npmjs.org".to_owned());
    let url = format!("{}/{}/latest", registry.trim_end_matches('/'), extension.node);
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
                Source::Application(version) => format!("{version}, the application's copy"),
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
        if !directory(extension)?.exists() {
            if name.is_some() {
                bail!(
                    "{} isn't installed; run `laravel extension install {}`",
                    extension.title,
                    extension.name
                );
            }
            continue;
        }
        any = true;
        let intact = intact(extension)?;
        // A copy missing its program installs again, at the version it was pinned to if it was...
        if let Ok(Some(Installed { version, pinned: true })) = installed(extension) {
            if intact.is_some() {
                style::info(format!(
                    "{} is pinned to {version}; run `laravel extension install {}` to upgrade it.",
                    extension.title, extension.name
                ));
            } else {
                install_version(extension, &version, true)?;
            }
            continue;
        }
        let latest = latest(extension)?;
        if intact.is_some_and(|installed| installed.version == latest) {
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
