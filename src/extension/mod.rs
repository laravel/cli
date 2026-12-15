//! Extensions: tools that run as `laravel <name>` and add commands of their own. Only the tools in
//! `REGISTRY` are extensions, so a package or a program on `PATH` can't add a command. Each tool
//! lives in its own repository, in any language, and ships as a Node.js package; the CLI holds only
//! what it needs to find, install, and run it, and shares no code with it.
//! `docs/extensions/usage.md` documents the API.
//!
//! The CLI runs an extension's program in its place with `LARAVEL_CLI`, the running CLI, and inside
//! an application with `LARAVEL_PROJECT_ROOT` and `LARAVEL_PROJECT_LANGUAGE` (`php`, `rust`, or
//! `go`), from the application's root. The program prints and asks in its own way.

mod cloud;
mod manage;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Result, anyhow, ensure};

use crate::project::Project;

pub use manage::manage;

pub static REGISTRY: &[Extension] = &[cloud::EXTENSION];

pub struct Extension {
    /// The command, as in `laravel cloud`.
    pub name: &'static str,
    /// The tool's name in messages.
    pub title: &'static str,
    pub description: &'static str,
    /// The tool's program, without `.exe` or `.cmd`.
    pub program: &'static str,
    /// The Node.js package that ships the tool, from npm's registry. An application that depends on
    /// it runs its own copy.
    pub node: &'static str,
    /// Commands the extension adds, such as `laravel deploy`. The CLI reserves their names, so
    /// `laravel -- <name>` reaches an application command with the same name.
    pub commands: &'static [ExtensionCommand],
}

/// A command an extension adds to the CLI, which the CLI runs itself, using the tool.
pub struct ExtensionCommand {
    pub name: &'static str,
    /// The command's syntax in help, such as `deploy [APPLICATION]`.
    pub usage: &'static str,
    pub description: &'static str,
    /// What the command does, which the error names when the tool is missing, such as `deploy
    /// this application`.
    pub purpose: &'static str,
    /// Run the command's arguments, given the application it runs in, if there is one.
    pub run: fn(&Tool, Option<&Project>, Vec<OsString>) -> Result<ExitCode>,
}

/// An extension's program, found where the CLI looks for it.
pub struct Tool {
    pub path: PathBuf,
    pub source: Source,
}

pub enum Source {
    /// The application's own copy of the extension's package, at this version.
    Application(String),
    Installed(manage::Installed),
    /// Named by `LARAVEL_CLI_EXTENSION_<NAME>`, such as a build of the tool's own repository.
    Local,
    /// Found on `PATH`, such as from a global install.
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

    /// A command running the tool, from the root of `project` when there is one.
    pub fn command_in(&self, project: Option<&Project>) -> Command {
        let mut command = self.command();
        if let Some(project) = project {
            command
                .env("LARAVEL_PROJECT_ROOT", project.root())
                .env("LARAVEL_PROJECT_LANGUAGE", project.language())
                .current_dir(project.root());
        }
        command
    }
}

/// What `laravel <name>` runs, when it isn't the application's command.
pub enum Entry {
    Tool(&'static Extension),
    Command(&'static Extension, &'static ExtensionCommand),
}

impl Entry {
    const fn name(&self) -> &'static str {
        match self {
            Self::Tool(extension) => extension.name,
            Self::Command(_, command) => command.name,
        }
    }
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
    fn locate(&self, root: Option<&Path>) -> Result<Option<Tool>> {
        let tool = |path, source| Some(Tool { path, source });
        if let Some(path) = self.local()? {
            return Ok(tool(path, Source::Local));
        }
        if let Some((path, version)) = root.and_then(|root| self.application_copy(root)) {
            return Ok(tool(path, Source::Application(version)));
        }
        if let Some(installed) = manage::installed(self)?
            && let Some(path) = self.installed_program()?
        {
            return Ok(tool(path, Source::Installed(installed)));
        }
        Ok(crate::toolchain::find(self.program).and_then(|path| tool(path, Source::Path)))
    }

    /// The tool's program in `directory`.
    pub fn program_in(&self, directory: &Path) -> Option<PathBuf> {
        crate::toolchain::find_in(directory, self.program)
    }

    /// The program `laravel extension install` installed, if it's still there.
    fn installed_program(&self) -> Result<Option<PathBuf>> {
        Ok(self.program_in(&crate::node::bin(&manage::directory(self)?)))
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

    /// The program and version of the application's copy of the extension's package, when the
    /// application installed it.
    fn application_copy(&self, root: &Path) -> Option<(PathBuf, String)> {
        let manifest = std::fs::read(root.join("node_modules").join(self.node).join("package.json")).ok()?;
        let manifest = serde_json::from_slice::<serde_json::Value>(&manifest).ok()?;
        let provides = match &manifest["bin"] {
            serde_json::Value::String(_) => self.node == self.program,
            bin => bin.get(self.program).is_some(),
        };
        if manifest["name"] != self.node || !provides {
            return None;
        }
        let path = self.program_in(&crate::node::bin(root))?;
        Some((path, manifest["version"].as_str().unwrap_or_default().to_owned()))
    }
}

/// Run `laravel <name> [args]`, or `laravel help <name>` when `help`: the extension's program, or a
/// command the extension adds, from the application's root when there's an application.
pub fn run(entry: Entry, args: Vec<OsString>, help: bool) -> Result<ExitCode> {
    let project = Project::find(&std::env::current_dir()?)?;
    let (extension, purpose) = match entry {
        Entry::Tool(extension) => (extension, None),
        Entry::Command(extension, command) => (extension, (!help).then_some(command.purpose)),
    };
    // Extensions are opt-in, so a missing one says how to install it, and how to reach an
    // application command its name hides...
    let Some(tool) = extension.locate(project.as_ref().map(Project::root))? else {
        let name = entry.name();
        let own = project.as_ref().map_or_else(String::new, |_| {
            let command = if help { format!("help {name}") } else { name.to_owned() };
            format!(", or `laravel -- {command}` for the application's own `{name}` command")
        });
        return Err(anyhow!(
            "{} isn't installed; run `laravel extension install {}`{}{own}",
            extension.title,
            extension.name,
            purpose.map(|purpose| format!(" to {purpose}")).unwrap_or_default()
        ));
    };
    match entry {
        Entry::Tool(_) => {
            let mut command = tool.command_in(project.as_ref());
            command.args(args);
            launch(command)
        }
        Entry::Command(_, command) => (command.run)(&tool, project.as_ref(), args),
    }
}

/// Run an extension's program in this process's place, exiting with its code.
pub fn launch(command: Command) -> Result<ExitCode> {
    let program = command.get_program().to_string_lossy().into_owned();
    crate::process::replace(command, &format!("couldn't run `{program}`"))
}
