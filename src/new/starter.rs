//! `laravel new` for Rust and Go: create an application from the starter app on GitHub.
//!
//! Until the frameworks are published, applications depend on framework checkouts by path. Each
//! checkout lives in `~/.laravel/sources/<stack>-<commits>`, keyed by the commits it holds, so
//! creating a newer application never changes the framework an older one builds against.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use toml_edit::DocumentMut;

use crate::{project, run, style};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stack {
    Rust,
    Go,
}

/// A repository under `LARAVEL_CLI_REPOSITORIES`, which defaults to `https://github.com`.
struct Source {
    /// The owner and name, such as `laravel/rust`.
    repository: &'static str,
    branch: &'static str,
}

impl Stack {
    const fn skeleton(self) -> Source {
        match self {
            Self::Rust => Source {
                repository: "laravel/rust",
                branch: "0.x",
            },
            Self::Go => Source {
                repository: "laravel/go",
                branch: "0.x",
            },
        }
    }

    /// The checkouts the application's manifest points at.
    const fn frameworks(self) -> &'static [Source] {
        match self {
            Self::Rust => &[
                Source {
                    repository: "laravel/rust-framework",
                    branch: "0.x",
                },
                Source {
                    repository: "laravel/rust-package",
                    branch: "main",
                },
                Source {
                    repository: "inertiajs/inertia-laravel-rust",
                    branch: "0.x",
                },
                Source {
                    repository: "laravel/vite-rust",
                    branch: "0.x",
                },
            ],
            Self::Go => &[Source {
                repository: "laravel/go-framework",
                branch: "0.x",
            }],
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Go => "go",
        }
    }

    /// The tools creating and running the application need, with where to get each.
    const fn tools(self) -> [(&'static str, &'static str); 3] {
        let compiler = match self {
            Self::Rust => ("cargo", "install Rust from https://rustup.rs"),
            Self::Go => ("go", "install Go from https://go.dev/dl"),
        };
        [
            ("git", "install Git from https://git-scm.com"),
            compiler,
            ("npm", "install Node.js from https://nodejs.org"),
        ]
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

pub fn create(name: &str, stack: Stack) -> Result<PathBuf> {
    if let Some(problem) = invalid_name(name) {
        bail!(problem);
    }
    let destination = std::env::current_dir()?.join(name);
    for (tool, install) in stack.tools() {
        ensure!(
            Command::new(run::program(tool)).arg("--version").output().is_ok(),
            "`{tool}` isn't installed; {install}"
        );
    }

    style::task("Downloading the starter app...", "Starter app downloaded", || {
        let sources = checkout_frameworks(stack)?;
        let result = scaffold(name, stack, &sources, &destination);
        if result.is_err() && destination.exists() {
            let _ = fs::remove_dir_all(&destination);
        }
        result
    })?;
    style::task("Installing npm dependencies...", "npm dependencies installed", || {
        let mut npm = Command::new(run::program("npm"));
        npm.args(["install", "--no-audit", "--no-fund", "--loglevel=error"]);
        let failure = format!("npm couldn't install dependencies in `{}`", destination.display());
        succeed(npm.current_dir(&destination), &failure)
    })?;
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

/// The directory holding the framework checkouts at their branches' current commits.
fn checkout_frameworks(stack: Stack) -> Result<PathBuf> {
    let mut key = stack.name().to_owned();
    for source in stack.frameworks() {
        let output = git(
            Command::new("git").args(["ls-remote", &url(source), &format!("refs/heads/{}", source.branch)]),
            source,
        )?;
        let commit = String::from_utf8_lossy(&output)
            .split_whitespace()
            .next()
            .map(str::to_owned);
        let commit = commit.with_context(|| format!("`{}` has no `{}` branch", url(source), source.branch))?;
        key.push('-');
        key.push_str(&commit[..commit.len().min(12)]);
    }

    let sources = std::env::home_dir()
        .context("couldn't find your home directory")?
        .join(".laravel/sources");
    let checkout = sources.join(&key);
    if checkout.is_dir() {
        return Ok(checkout);
    }
    fs::create_dir_all(&sources).with_context(|| format!("couldn't create `{}`", sources.display()))?;
    let partial = sources.join(format!(".{key}-{}", std::process::id()));
    let result = (|| {
        for source in stack.frameworks() {
            clone(source, &partial.join(source.directory()))?;
        }
        match fs::rename(&partial, &checkout) {
            // Another `laravel new` finished the same checkout first...
            Err(_) if checkout.is_dir() => Ok(()),
            result => result.with_context(|| format!("couldn't create `{}`", checkout.display())),
        }
    })();
    if partial.exists() {
        let _ = fs::remove_dir_all(&partial);
    }
    result.map(|()| checkout)
}

/// Copy the starter app into `destination` and point it at the checkouts in `sources`.
fn scaffold(name: &str, stack: Stack, sources: &Path, destination: &Path) -> Result<()> {
    clone(&stack.skeleton(), destination)?;
    fs::remove_dir_all(destination.join(".git"))?;

    match stack {
        Stack::Rust => {
            let path = destination.join("Cargo.toml");
            ensure!(
                project::is_rust_app(&path)?,
                "the starter app isn't a Laravel Rust application"
            );
            let mut manifest = fs::read_to_string(&path)?.parse::<DocumentMut>()?;
            manifest["package"]["name"] = toml_edit::value(name);
            for (dependency, directory) in [
                ("laravel-rust", "rust-framework"),
                ("laravel-rust-package", "rust-package"),
            ] {
                let path = sources.join(directory);
                let path = path
                    .to_str()
                    .context("your home directory's path must be valid Unicode")?;
                ensure!(
                    manifest["dependencies"][dependency].get("path").is_some(),
                    "the starter app has no path dependency on `{dependency}`"
                );
                manifest["dependencies"][dependency]["path"] = toml_edit::value(path);
            }
            fs::write(&path, manifest.to_string())?;
        }
        Stack::Go => {
            let framework = sources.join("go-framework");
            let mut edit = Command::new(run::program("go"));
            edit.arg("mod").arg("edit").arg({
                let mut replace = std::ffi::OsString::from("-replace=github.com/laravel/go-framework=");
                replace.push(&framework);
                replace
            });
            succeed(
                edit.current_dir(destination),
                "couldn't point the application at the framework",
            )?;
        }
    }

    let example =
        fs::read_to_string(destination.join(".env.example")).context("the starter app has no `.env.example`")?;
    fs::write(destination.join(".env"), with_key(&example)?)?;
    succeed(
        Command::new("git").args(["init", "--quiet"]).current_dir(destination),
        "couldn't initialize a Git repository",
    )
}

/// `.env.example` with a new `APP_KEY`, in the form `key:generate` writes.
fn with_key(example: &str) -> Result<String> {
    let mut key = [0; 32];
    getrandom::fill(&mut key).map_err(|error| anyhow::anyhow!("couldn't generate an application key: {error}"))?;
    let line = format!(
        "APP_KEY=base64:{}",
        base64::engine::general_purpose::STANDARD.encode(key)
    );
    let mut replaced = false;
    let mut env = example
        .lines()
        .map(|existing| match existing {
            "APP_KEY=" if !replaced => {
                replaced = true;
                line.as_str()
            }
            existing => existing,
        })
        .collect::<Vec<_>>()
        .join("\n");
    env.push('\n');
    if !replaced {
        env.push_str(&line);
        env.push('\n');
    }
    Ok(env)
}

impl Source {
    /// The checkout's directory, which the manifests' sibling paths name.
    fn directory(&self) -> &'static str {
        self.repository.rsplit('/').next().unwrap_or(self.repository)
    }
}

fn url(source: &Source) -> String {
    let base = std::env::var("LARAVEL_CLI_REPOSITORIES").unwrap_or_else(|_| "https://github.com".to_owned());
    format!("{}/{}", base.trim_end_matches('/'), source.repository)
}

fn clone(source: &Source, destination: &Path) -> Result<()> {
    let mut command = Command::new("git");
    command
        .args([
            "clone",
            "--quiet",
            "--depth",
            "1",
            "--branch",
            source.branch,
            &url(source),
        ])
        .arg(destination);
    git(&mut command, source).map(drop)
}

/// Run Git without letting it prompt for credentials under a spinner.
fn git(command: &mut Command, source: &Source) -> Result<Vec<u8>> {
    let output = command
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .context("couldn't run Git")?;
    if !output.status.success() {
        bail!(
            "couldn't download `{}`; check that your Git credentials can read it, such as with `gh auth setup-git`\n{}",
            url(source),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output.stdout)
}

/// Run `command`, showing its output only when it fails.
fn succeed(command: &mut Command, failure: &str) -> Result<()> {
    let output = command.output().with_context(|| failure.to_owned())?;
    if !output.status.success() {
        let mut detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        if detail.is_empty() {
            detail = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        }
        bail!("{failure}\n{detail}");
    }
    Ok(())
}
