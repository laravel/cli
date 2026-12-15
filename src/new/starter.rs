//! `laravel new` for Rust and Go: create an application from the starter app's latest release on GitHub.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail, ensure};
use toml_edit::DocumentMut;

use crate::env;
use crate::extension::Step;
use crate::node::PackageManager;
use crate::run::{self, succeed};
use crate::{project, style, toolchain, update};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stack {
    Rust,
    Go,
}

impl Stack {
    /// The starter app's GitHub repository.
    pub const fn github_repository(self) -> &'static str {
        match self {
            Self::Rust => "laravel/rust",
            Self::Go => "laravel/go",
        }
    }

    /// The starter app's repository.
    fn repository(self) -> String {
        update::github(self.github_repository())
    }
}

/// Why `name` can't name a new Rust or Go application, if it can't.
pub fn invalid_name(name: &str) -> Option<String> {
    if !(name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')))
    {
        return Some(
            "application names must start with a letter and contain only letters, digits, hyphens or underscores"
                .to_owned(),
        );
    }
    let destination = std::env::current_dir().ok()?.join(name);
    destination
        .exists()
        .then(|| format!("`{}` already exists; choose another name", destination.display()))
}

/// Create the application. With `host` false, an extension finishes it elsewhere with
/// [`steps`], so this machine needs neither npm nor Rust or Go.
pub fn create(name: &str, stack: Stack, interactive: bool, host: bool) -> Result<PathBuf> {
    if let Some(problem) = invalid_name(name) {
        bail!(problem);
    }
    let destination = std::env::current_dir()?.join(name);
    if host {
        // Check for a package manager first, so a missing one doesn't fail the command after
        // installing Rust or Go...
        PackageManager::preferred()?;
        toolchain::ensure(stack, interactive)?;
    }

    style::task("Downloading the starter app...", "Starter app downloaded", || {
        let repository = stack.repository();
        let tag = update::latest_release(&repository, 30)?
            .with_context(|| format!("`{repository}` has no stable release yet"))?;
        fs::create_dir(&destination).with_context(|| format!("couldn't create `{}`", destination.display()))?;
        let result = scaffold(
            name,
            stack,
            &format!("{repository}/archive/refs/tags/{tag}.tar.gz"),
            &destination,
            host,
        );
        if result.is_err() {
            let _ = fs::remove_dir_all(&destination);
        }
        result
    })?;
    if !host {
        return Ok(destination);
    }
    // The starter's lockfile is npm's, but a new application can start with any of them...
    let manager = PackageManager::preferred()?;
    let name = manager.name();
    style::task(
        &format!("Installing {name} dependencies..."),
        &format!("{name} dependencies installed"),
        || {
            let failure = format!("{name} couldn't install dependencies in `{}`", destination.display());
            succeed(&mut manager.install_dependencies(&destination), &failure)?;
            // The application keeps the lockfile of the manager that installed it...
            if manager != PackageManager::Npm {
                let _ = fs::remove_file(destination.join("package-lock.json"));
            }
            Ok(())
        },
    )?;
    style::task("Compiling the application...", "Application compiled", || {
        let built = match stack {
            Stack::Rust => run::build_rust(&destination, false),
            Stack::Go => run::build_go(&destination, false),
        };
        built.map(drop).map_err(|error| match error.downcast::<run::Failed>() {
            Ok(failed) => anyhow::anyhow!(
                "couldn't compile `{}`\n{}",
                destination.display(),
                failed.diagnostics.trim_end()
            ),
            Err(error) => error,
        })
    })?;

    Ok(destination)
}

/// The steps that finish an application [`create`] didn't build on this machine.
pub fn steps(stack: Stack, destination: &Path) -> Result<Vec<Step>> {
    let mut steps = Vec::new();
    let compile = match stack {
        Stack::Rust => Step::new(
            "Compiling the application...",
            "Application compiled",
            &["cargo", "build"],
        ),
        Stack::Go => {
            let module = framework(destination)?;
            steps.push(Step::new(
                "Updating the framework...",
                "Framework updated",
                &["go", "get", &module],
            ));
            Step::new(
                "Compiling the application...",
                "Application compiled",
                &["go", "build", "-o", "app", "."],
            )
        }
    };
    steps.extend([
        Step::new(
            "Installing npm dependencies...",
            "npm dependencies installed",
            &["npm", "install", "--no-audit", "--no-fund", "--loglevel=error"],
        ),
        compile,
        Step::new(
            "Running database migrations...",
            "Database migrated",
            &["laravel", "migrate"],
        ),
    ]);
    Ok(steps)
}

/// The newest `go.laravel.com` compatible with the one the starter's `go.mod` requires, for `go get`.
fn framework(destination: &Path) -> Result<String> {
    let query = fs::read_to_string(destination.join("go.mod"))
        .ok()
        .and_then(|manifest| compatible_framework(&manifest))
        .context("the starter app isn't a Laravel Go application")?;
    Ok(format!("go.laravel.com@{query}"))
}

/// Unpack the starter app's `archive` into `destination` and name the application `name`.
fn scaffold(name: &str, stack: Stack, archive: &str, destination: &Path, host: bool) -> Result<()> {
    download(archive, destination)?;

    match stack {
        Stack::Rust => {
            let path = destination.join("Cargo.toml");
            ensure!(
                project::is_rust_app(&path)?,
                "the starter app isn't a Laravel Rust application"
            );
            let mut manifest = fs::read_to_string(&path)?.parse::<DocumentMut>()?;
            manifest["package"]["name"] = toml_edit::value(name);
            fs::write(&path, manifest.to_string())?;
        }
        // Cargo resolves the Rust starter's `laravel-rust` to its newest compatible release, but Go
        // builds with the exact version `go.mod` requires, so ask Go for the newest compatible one...
        Stack::Go => {
            let module = framework(destination)?;
            if host {
                let mut go = run::tool("go");
                go.args(["get", &module]).current_dir(destination);
                succeed(&mut go, &format!("Go couldn't get `{module}`"))?;
            }
        }
    }

    let example =
        fs::read_to_string(destination.join(".env.example")).context("the starter app has no `.env.example`")?;
    fs::write(destination.join(".env"), env::with_key(&example)?)?;
    Ok(())
}

/// The `go get` version query for releases compatible with the `go.laravel.com` version that
/// `manifest` (a `go.mod`) requires, by Cargo's rules: `v0.1` for `v0.1.0`, and `v1` for `v1.2.0`.
fn compatible_framework(manifest: &str) -> Option<String> {
    let version = manifest.lines().find_map(|line| {
        let mut words = line.split_whitespace().skip_while(|word| *word == "require");
        if words.next()? != "go.laravel.com" {
            return None;
        }
        words.next()
    })?;
    let mut parts = version.split('.');
    let major = parts.next()?;
    Some(match major {
        "v0" => format!("v0.{}", parts.next()?),
        major => major.to_owned(),
    })
}

/// Extract the `.tar.gz` at `archive` into `destination`, without the archive's top directory.
fn download(archive: &str, destination: &Path) -> Result<()> {
    let mut curl = Command::new("curl")
        .args(["-fsSL", "--connect-timeout", "30", archive])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("couldn't run `curl`")?;
    let stdout = curl.stdout.take().context("couldn't read `curl`'s output")?;
    let tar = Command::new("tar")
        .args(["-xzf", "-", "--strip-components=1", "-C"])
        .arg(destination)
        .stdin(stdout)
        .output();
    let curl = curl.wait_with_output().context("couldn't run `curl`")?;

    // A failed download also fails `tar`, so its error explains less...
    if !curl.status.success() {
        bail!(
            "couldn't download `{archive}`\n{}",
            String::from_utf8_lossy(&curl.stderr).trim()
        );
    }
    let tar = tar.context("couldn't run `tar`")?;
    if !tar.status.success() {
        bail!(
            "couldn't extract `{archive}`\n{}",
            String::from_utf8_lossy(&tar.stderr).trim()
        );
    }
    Ok(())
}
