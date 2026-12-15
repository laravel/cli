//! Extensions: tools that run as `laravel <name>`, add commands of their own, and hook into
//! `laravel new` and application commands. Only the tools in `REGISTRY` are extensions, so a
//! package or a program on `PATH` can't add a command. Each tool lives in its own repository, in
//! any language, and ships as that repository's GitHub releases or as an npm package; the CLI holds
//! only what it needs to find, install, and run it, and shares no code with it.
//! `docs/extensions/usage.md` documents the API.
//!
//! The CLI runs an extension's program in its place with `LARAVEL_CLI`, the running CLI, and inside
//! an application with `LARAVEL_PROJECT_ROOT` and `LARAVEL_PROJECT_LANGUAGE` (`php`, `rust`, or
//! `go`), from the application's root. The program prints and asks in its own way.
// No registered extension uses every part yet, such as wraps and version checks.
#![allow(dead_code)]

mod cloud;
mod manage;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, bail, ensure};

use crate::project::Project;
use crate::{prompt, style, update};

pub use manage::manage;

/// Every extension, in the order hooks run.
pub static REGISTRY: &[Extension] = &[cloud::EXTENSION];

pub struct Extension {
    /// The command, as in `laravel cloud`.
    pub name: &'static str,
    /// The tool's name in messages.
    pub title: &'static str,
    pub description: &'static str,
    /// The tool's program, without `.exe`.
    pub program: &'static str,
    /// The Node.js package that ships the tool, if one does, from npm's registry. An application's
    /// copy from it wins over the CLI's, and its latest version names the latest release, which is
    /// otherwise the repository's.
    pub node: Option<&'static str>,
    /// Where the CLI downloads the tool's archive from, or `None` for a tool its Node.js package
    /// alone ships, which `laravel extension install` installs with npm.
    pub release: Option<Release>,
    pub new: Option<New>,
    /// Run the application's commands, including `laravel dev`, through the tool.
    pub wrap: Option<Wrap>,
    /// Run the application's commands, including `laravel dev`, in the tool's place.
    pub takeover: Option<Takeover>,
    /// Commands the extension adds, such as `laravel secret`. The CLI reserves their names, so
    /// `laravel -- <name>` reaches an application command with the same name.
    pub commands: &'static [ExtensionCommand],
}

pub type NewAsk = fn(&Tool, &str, bool) -> Result<Option<Vec<OsString>>>;

/// Hooks for an extension that runs new applications, such as in containers. `laravel new` asks
/// before the application exists, so the toolchain an accepted offer replaces isn't installed here.
pub struct New {
    /// Offer to run the application, given its language and whether the developer is there to
    /// answer: the tool's arguments that set it up, or `None` when declined.
    pub ask: NewAsk,
    /// Set the created application up with `ask`'s arguments, then run the steps that finish it.
    pub setup: fn(&Tool, &Project, &[OsString], &[Step]) -> Result<()>,
}

/// A command that finishes a new application, such as `npm install`, with its spinner's messages.
pub struct Step {
    pub running: &'static str,
    pub done: &'static str,
    pub command: Vec<OsString>,
}

impl Step {
    pub fn new(running: &'static str, done: &'static str, command: &[&str]) -> Self {
        Self {
            running,
            done,
            command: command.iter().map(OsString::from).collect(),
        }
    }
}

/// An extension's accepted offer to run the application `laravel new` is creating.
pub struct Adoption {
    tool: Tool,
    new: &'static New,
    args: Vec<OsString>,
}

impl Adoption {
    /// The command that sets the application up again, such as `laravel <name> install`.
    pub fn command(&self) -> String {
        std::iter::once(format!("laravel {}", self.tool.extension.name))
            .chain(self.args.iter().map(|arg| arg.to_string_lossy().into_owned()))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Set up the application at `directory` and run `steps` there. A failure only warns, since the
    /// application exists without it, and returns `false`.
    pub fn setup(self, directory: &Path, steps: &[Step]) -> Result<bool> {
        // The application itself, never one in a directory above it...
        let result = Project::find(directory)
            .and_then(|project| {
                project
                    .filter(|project| project.root() == directory)
                    .context("couldn't find the new application")
            })
            .and_then(|project| (self.new.setup)(&self.tool, &project, &self.args, steps));
        match result {
            Err(error) if error.is::<prompt::Cancelled>() => Err(error),
            Err(error) => {
                style::warn(format!(
                    "{} couldn't set up the application: {error:#}",
                    self.tool.extension.title
                ));
                Ok(false)
            }
            Ok(()) => Ok(true),
        }
    }
}

/// Where the CLI downloads an extension from: a GitHub release with an archive per platform and a
/// file of SHA-256 checksums in `sha256sum`'s format.
pub struct Release {
    pub repository: &'static str,
    pub tag: fn(&str) -> String,
    /// This platform's archive, or `None` when the tool isn't built for it.
    pub archive: Option<&'static str>,
    pub checksums: fn(&str) -> String,
}

pub struct Wrap {
    pub applies: fn(&Path) -> bool,
    /// Get the application's command ready to run through the tool, such as by setting its
    /// environment, and return the tool's arguments before it.
    pub prepare: fn(&Tool, &Project, &mut Command) -> Result<Vec<OsString>>,
    /// Why the application runs through the tool, for the error when the tool is missing.
    pub reason: &'static str,
}

/// An extension that runs the application's commands in the CLI's place, such as inside a container,
/// so the CLI doesn't build or run them on this machine.
pub struct Takeover {
    pub applies: fn(&Path) -> bool,
    /// The tool's arguments for an application command's arguments, or for `laravel dev` when `None`.
    pub args: fn(Option<&[OsString]>) -> Vec<OsString>,
}

/// A command an extension adds to the CLI, which the CLI runs itself, using the tool.
pub struct ExtensionCommand {
    pub name: &'static str,
    /// The command's syntax in help, such as `secret <NAME>`.
    pub usage: &'static str,
    pub description: &'static str,
    /// What the command does, which the error names when the tool is missing, such as `deploy
    /// this application`.
    pub purpose: &'static str,
    pub run: fn(&Tool, Vec<OsString>) -> Result<ExitCode>,
}

/// An extension's program, found where the CLI looks for it.
pub struct Tool {
    pub extension: &'static Extension,
    pub path: PathBuf,
    pub source: Source,
}

pub enum Source {
    /// The application's own copy, from the extension's npm package.
    Application {
        version: String,
        manager: Option<crate::node::PackageManager>,
    },
    Installed(manage::Installed),
    /// Named by `LARAVEL_CLI_EXTENSION_<NAME>`, such as a build of the tool's own repository.
    Local,
    /// Found on `PATH`, such as from Homebrew.
    Path,
}

impl Tool {
    /// A command running the tool, which finds Rust and Go where their installers put them.
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.path);
        command.env("PATH", crate::toolchain::path());
        if let Ok(cli) = std::env::current_exe() {
            command.env("LARAVEL_CLI", cli);
        }
        command
    }

    /// A command running the tool for `project`, from its root.
    pub fn command_for(&self, project: &Project) -> Command {
        let mut command = self.command();
        command
            .env("LARAVEL_PROJECT_ROOT", project.root())
            .env("LARAVEL_PROJECT_LANGUAGE", project.language())
            .current_dir(project.root());
        command
    }

    /// The tool's version: from its npm package or `installed.toml`, or asked of the program.
    pub fn version(&self) -> Result<String> {
        match &self.source {
            Source::Application { version, .. } => Ok(version.clone()),
            Source::Installed(installed) => Ok(installed.version.clone()),
            Source::Local | Source::Path => {
                let output = self
                    .command()
                    .arg("--version")
                    .output()
                    .with_context(|| format!("couldn't run `{}`", self.path.display()))?;
                String::from_utf8_lossy(&output.stdout)
                    .split_whitespace()
                    .last()
                    .map(|version| version.trim_start_matches('v').to_owned())
                    .with_context(|| format!("couldn't find the version of `{}`", self.path.display()))
            }
        }
    }

    pub fn require_version(&self, minimum: &str, purpose: &str) -> Result<()> {
        let version = self.version()?;
        if update::version(&version) >= update::version(minimum) {
            return Ok(());
        }
        let Extension { title, name, node, .. } = self.extension;
        let fix = match self.source {
            Source::Application { manager, .. } => {
                let package = node.unwrap_or(name);
                match manager {
                    Some(manager) => format!("run `{}`", manager.update(package)),
                    None => format!("update the application's `{package}` package"),
                }
            }
            Source::Installed(_) | Source::Local | Source::Path => {
                format!("run `laravel extension install {name}`")
            }
        };
        bail!(
            "{purpose} needs {title} {minimum} or later, but `{}` is {version}; {fix}",
            self.path.display()
        )
    }
}

/// What `laravel <name>` runs, when it isn't the application's command.
pub enum Entry {
    Tool(&'static Extension),
    Command(&'static Extension, &'static ExtensionCommand),
}

pub fn find(name: &str) -> Option<&'static Extension> {
    REGISTRY.iter().find(|extension| extension.name == name)
}

pub fn entry(name: &str) -> Option<Entry> {
    find(name).map(Entry::Tool).or_else(|| {
        REGISTRY.iter().find_map(|extension| {
            let command = extension.commands.iter().find(|command| command.name == name)?;
            Some(Entry::Command(extension, command))
        })
    })
}

impl Extension {
    /// The tool: the build `LARAVEL_CLI_EXTENSION_<NAME>` names, then the application's copy, then
    /// the one `laravel extension install` put in `~/.laravel/extensions`, then one on `PATH`.
    fn locate(&'static self, root: Option<&Path>) -> Result<Option<Tool>> {
        let tool = |path, source| {
            Some(Tool {
                extension: self,
                path,
                source,
            })
        };
        if let Some(path) = self.local()? {
            return Ok(tool(path, Source::Local));
        }
        if let Some((path, version)) = root.and_then(|root| self.application_copy(root)) {
            let manager = root.and_then(crate::node::PackageManager::of);
            return Ok(tool(path, Source::Application { version, manager }));
        }
        if let Some(installed) = manage::installed(self)? {
            let directory = manage::directory(self)?;
            if let Some(path) = self
                .program_in(&directory)
                .or_else(|| self.program_in(&crate::node::bin(&directory)))
            {
                return Ok(tool(path, Source::Installed(installed)));
            }
        }
        let on_path = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .find_map(|directory| self.program_in(&directory));
        Ok(on_path.and_then(|path| tool(path, Source::Path)))
    }

    /// The tool's program in `directory`: `<program>.exe` on Windows, or the `.cmd` launcher npm
    /// writes for a Node.js program, and `<program>` elsewhere.
    pub fn program_in(&self, directory: &Path) -> Option<PathBuf> {
        let names: &[&str] = if cfg!(windows) { &[".exe", ".cmd"] } else { &[""] };
        names
            .iter()
            .map(|suffix| directory.join(format!("{}{suffix}", self.program)))
            .find(|path| path.is_file())
    }

    /// The variable that points the CLI at a build of the tool, such as `LARAVEL_CLI_EXTENSION_CLOUD`.
    pub fn local_variable(&self) -> String {
        format!(
            "LARAVEL_CLI_EXTENSION_{}",
            self.name.to_ascii_uppercase().replace('-', "_")
        )
    }

    /// The build of the tool that `local_variable` names, for developing it from its own repository.
    fn local(&self) -> Result<Option<PathBuf>> {
        let variable = self.local_variable();
        let Some(path) = std::env::var_os(&variable).filter(|path| !path.is_empty()) else {
            return Ok(None);
        };
        let path = PathBuf::from(path);
        ensure!(
            path.is_file(),
            "`{variable}` names `{}`, which doesn't exist",
            path.display()
        );
        Ok(Some(path))
    }

    /// `node_modules/.bin/<program>` and its version, when the extension's npm package installed it.
    fn application_copy(&self, root: &Path) -> Option<(PathBuf, String)> {
        let modules = root.join("node_modules");
        let package = self.node?;
        let manifest = std::fs::read(modules.join(package).join("package.json")).ok()?;
        let manifest = serde_json::from_slice::<serde_json::Value>(&manifest).ok()?;
        let provides = match &manifest["bin"] {
            serde_json::Value::String(_) => package == self.program,
            bin => bin.get(self.program).is_some(),
        };
        if manifest["name"] != package || !provides {
            return None;
        }
        let shim = if cfg!(windows) { ".cmd" } else { "" };
        let path = Some(modules.join(".bin").join(format!("{}{shim}", self.program))).filter(|path| path.is_file())?;
        Some((path, manifest["version"].as_str().unwrap_or_default().to_owned()))
    }

    /// The tool. Extensions are opt-in, so a missing one fails with how to install it, and what
    /// for, when a command it adds needs it.
    fn require(&'static self, root: Option<&Path>, purpose: Option<&str>) -> Result<Tool> {
        match self.locate(root)? {
            Some(tool) => Ok(tool),
            None => bail!(
                "{} isn't installed; run `laravel extension install {}`{}",
                self.title,
                self.name,
                purpose.map(|purpose| format!(" to {purpose}")).unwrap_or_default()
            ),
        }
    }
}

/// Run `laravel <name> [args]`: the extension's program from the application's root when there's
/// an application, or a command the extension adds.
pub fn run(entry: Entry, args: Vec<OsString>) -> Result<ExitCode> {
    let project = Project::find(&std::env::current_dir()?)?;
    let root = project.as_ref().map(Project::root);
    match entry {
        Entry::Tool(extension) => {
            let tool = extension.require(root, None)?;
            let mut command = match &project {
                Some(project) => tool.command_for(project),
                None => tool.command(),
            };
            command.args(args);
            launch(command)
        }
        Entry::Command(extension, command) => (command.run)(&extension.require(root, Some(command.purpose))?, args),
    }
}

/// Run an extension's program in this process's place, exiting with its code.
pub fn launch(command: Command) -> Result<ExitCode> {
    let program = command.get_program().to_string_lossy().into_owned();
    crate::process::replace(command, &format!("couldn't run `{program}`"))
}

/// The command that runs the application's command with `args`, or `laravel dev` when `None`, in the
/// CLI's place, when an extension takes over the application's commands.
pub fn takeover(project: &Project, args: Option<&[OsString]>) -> Result<Option<Command>> {
    let root = project.root();
    let Some((extension, takeover)) = taken_over_by(root) else {
        return Ok(None);
    };
    let tool = extension
        .require(Some(root), None)
        .with_context(|| format!("this application's commands run through {}", extension.title))?;
    let mut command = tool.command_for(project);
    command.args((takeover.args)(args));
    Ok(Some(command))
}

/// Run `command`, an application command or `laravel dev`, through the extension that wraps the
/// application's commands, or in this process's place when none does. A missing tool fails rather
/// than run the command without it.
pub fn run_wrapped(project: &Project, command: Command) -> Result<ExitCode> {
    match wrap(project, &command)? {
        Some(wrapped) => launch(wrapped),
        None => crate::run::replace(command),
    }
}

fn wrap(project: &Project, command: &Command) -> Result<Option<Command>> {
    let root = project.root();
    let Some((extension, wrap)) = REGISTRY
        .iter()
        .find_map(|extension| Some((extension, extension.wrap.as_ref()?)).filter(|(_, wrap)| (wrap.applies)(root)))
    else {
        return Ok(None);
    };
    let mut command = clone(command);
    let tool = extension.require(Some(root), None).with_context(|| {
        format!(
            "this application's commands run through {} because {}",
            extension.title, wrap.reason
        )
    })?;
    let args = (wrap.prepare)(&tool, project, &mut command)?;
    let mut wrapped = tool.command();
    wrapped.args(args).arg(command.get_program()).args(command.get_args());
    wrapped.current_dir(command.get_current_dir().unwrap_or(root));
    for (key, value) in command.get_envs() {
        match value {
            Some(value) => wrapped.env(key, value),
            None => wrapped.env_remove(key),
        };
    }
    Ok(Some(wrapped))
}

fn clone(command: &Command) -> Command {
    let mut copy = Command::new(command.get_program());
    copy.args(command.get_args());
    if let Some(directory) = command.get_current_dir() {
        copy.current_dir(directory);
    }
    for (key, value) in command.get_envs() {
        match value {
            Some(value) => copy.env(key, value),
            None => copy.env_remove(key),
        };
    }
    copy
}

/// The first installed extension that offers to run the new application in `language` and is
/// accepted. An offer that fails only warns.
pub fn adopt(language: &str, interactive: bool) -> Result<Option<Adoption>> {
    for extension in REGISTRY {
        let Some(new) = &extension.new else {
            continue;
        };
        let Ok(Some(tool)) = extension.locate(None) else {
            continue;
        };
        match (new.ask)(&tool, language, interactive) {
            Err(error) if error.is::<prompt::Cancelled>() => return Err(error),
            Err(error) => style::warn(format!("{}: {error:#}", extension.title)),
            Ok(Some(args)) => return Ok(Some(Adoption { tool, new, args })),
            Ok(None) => {}
        }
    }
    Ok(None)
}

fn taken_over_by(root: &Path) -> Option<(&'static Extension, &'static Takeover)> {
    REGISTRY.iter().find_map(|extension| {
        Some((extension, extension.takeover.as_ref()?)).filter(|(_, takeover)| (takeover.applies)(root))
    })
}

pub fn taken_over(root: &Path) -> bool {
    taken_over_by(root).is_some()
}
