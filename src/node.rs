//! Node.js package managers: the one an application uses, and the one the CLI runs when it has a
//! choice, preferring npm, pnpm, Bun, and Yarn in that order.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Result, bail};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageManager {
    Npm,
    Pnpm,
    Yarn,
    Bun,
}

use PackageManager::{Bun, Npm, Pnpm, Yarn};

/// In order of preference, when an application has more than one lockfile or more than one is installed.
const ALL: [PackageManager; 4] = [Npm, Pnpm, Bun, Yarn];

impl PackageManager {
    pub const fn name(self) -> &'static str {
        match self {
            Npm => "npm",
            Pnpm => "pnpm",
            Yarn => "yarn",
            Bun => "bun",
        }
    }

    fn named(name: &str) -> Option<Self> {
        ALL.into_iter().find(|manager| manager.name() == name)
    }

    /// The one the application at `root` uses: its `package.json`'s `packageManager`, then its
    /// lockfile, preferring npm, pnpm, Bun, and Yarn in that order.
    pub fn of(root: &Path) -> Option<Self> {
        let declared = std::fs::read(root.join("package.json"))
            .ok()
            .and_then(|manifest| serde_json::from_slice::<serde_json::Value>(&manifest).ok())
            .and_then(|manifest| {
                let field = manifest["packageManager"].as_str()?;
                Self::named(field.split('@').next()?)
            });
        declared.or_else(|| {
            [
                ("package-lock.json", Npm),
                ("pnpm-lock.yaml", Pnpm),
                ("bun.lock", Bun),
                ("bun.lockb", Bun),
                ("yarn.lock", Yarn),
            ]
            .into_iter()
            .find_map(|(lockfile, manager)| root.join(lockfile).is_file().then_some(manager))
        })
    }

    /// `LARAVEL_CLI_PACKAGE_MANAGER`, or else the first one that's installed.
    pub fn preferred() -> Result<Self> {
        if let Some(name) = std::env::var("LARAVEL_CLI_PACKAGE_MANAGER")
            .ok()
            .filter(|name| !name.is_empty())
        {
            return match Self::named(&name) {
                Some(manager) if manager.is_installed() => Ok(manager),
                Some(_) => bail!("`LARAVEL_CLI_PACKAGE_MANAGER` is `{name}`, which isn't installed"),
                None => bail!("`LARAVEL_CLI_PACKAGE_MANAGER` is `{name}`; use `npm`, `pnpm`, `bun`, or `yarn`"),
            };
        }
        match ALL.into_iter().find(|manager| manager.is_installed()) {
            Some(manager) => Ok(manager),
            None => bail!("Node.js isn't installed; install it from https://nodejs.org"),
        }
    }

    /// The one the application at `root` uses when it's installed, or else the preferred one.
    pub fn for_app(root: &Path) -> Result<Self> {
        match Self::of(root) {
            Some(manager) if manager.is_installed() => Ok(manager),
            _ => Self::preferred(),
        }
    }

    fn is_installed(self) -> bool {
        crate::toolchain::find(self.name()).is_some()
    }

    /// A command running the package manager: the program found on `PATH`, which on Windows may be
    /// its `.exe` or its `.cmd` launcher.
    fn command(self) -> Command {
        let mut command = match crate::toolchain::find(self.name()) {
            Some(program) => Command::new(program),
            None => Command::new(crate::run::program(self.name())),
        };
        command.env("PATH", crate::toolchain::path());
        command
    }

    /// A command that installs the dependencies of the application at `root`.
    pub fn install_dependencies(self, root: &Path) -> Command {
        let mut command = self.command();
        command.arg("install").current_dir(root);
        match self {
            Npm => command.args(["--no-audit", "--no-fund", "--loglevel=error"]),
            // An install writes the lockfile, which Yarn 2+ refuses in CI by default...
            Yarn => command.env("YARN_ENABLE_IMMUTABLE_INSTALLS", "false"),
            Pnpm | Bun => &mut command,
        };
        command
    }

    /// A command that runs the `script` in the `package.json` of the application at `root`.
    pub fn run(self, script: &str, root: &Path) -> Command {
        let mut command = self.command();
        command.args(["run", script]).current_dir(root);
        command
    }

    /// A command that installs `package`, such as `@laravel/cloud-cli@1.2.3`, and its production
    /// dependencies into `directory`, which holds a `package.json` of its own.
    pub fn add(self, package: &str, directory: &Path, registry: Option<&str>) -> Command {
        let mut command = self.command();
        command.current_dir(directory);
        match self {
            Npm => command.args(["install", "--omit=dev", "--no-audit", "--no-fund", "--loglevel=error"]),
            // pnpm's links are absolute on Windows, so they'd break when the CLI moves the
            // installed copy into place; a hoisted `node_modules` has none...
            Pnpm => command.args(["add", "--prod", "--ignore-workspace", "--config.node-linker=hoisted"]),
            Bun => command.args(["add", "--production"]),
            // Yarn 2+ would otherwise use Plug'n'Play, which writes no `node_modules/.bin`...
            Yarn => command
                .arg("add")
                .env("YARN_NODE_LINKER", "node-modules")
                .env("YARN_ENABLE_IMMUTABLE_INSTALLS", "false"),
        };
        command.arg(package);
        if let Some(registry) = registry {
            match self {
                // Yarn 1 reads `YARN_REGISTRY`, and Yarn 2+ `YARN_NPM_REGISTRY_SERVER`...
                Yarn => command
                    .env("YARN_REGISTRY", registry)
                    .env("YARN_NPM_REGISTRY_SERVER", registry),
                Npm | Pnpm | Bun => command.arg(format!("--registry={registry}")),
            };
        }
        command
    }
}

pub fn bin(directory: &Path) -> PathBuf {
    directory.join("node_modules").join(".bin")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_the_applications_package_manager() {
        let app = tempfile::tempdir().unwrap();
        let lockfile = |name: &str| std::fs::write(app.path().join(name), "").unwrap();
        assert_eq!(PackageManager::of(app.path()), None);

        lockfile("yarn.lock");
        assert_eq!(PackageManager::of(app.path()), Some(Yarn));
        lockfile("bun.lock");
        assert_eq!(PackageManager::of(app.path()), Some(Bun));
        lockfile("pnpm-lock.yaml");
        assert_eq!(PackageManager::of(app.path()), Some(Pnpm));
        lockfile("package-lock.json");
        assert_eq!(PackageManager::of(app.path()), Some(Npm));

        std::fs::write(app.path().join("package.json"), r#"{"packageManager": "yarn@4.5.0"}"#).unwrap();
        assert_eq!(PackageManager::of(app.path()), Some(Yarn));
    }
}
