//! Extensions: tools that run as `laravel <name>` and hook into `laravel new` and application
//! commands. Only the tools in `REGISTRY` are extensions, so a package or a program on `PATH` can't
//! add a command.

mod manage;
mod varlock;

use std::ffi::OsString;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, bail};

use crate::project::Project;
use crate::{agent, prompt, style};

pub use manage::manage;

/// Every extension, in the order hooks run.
pub static REGISTRY: &[Extension] = &[varlock::EXTENSION];

pub struct Extension {
    /// The command, as in `laravel varlock`.
    pub name: &'static str,
    /// The tool's name in messages.
    pub title: &'static str,
    pub description: &'static str,
    /// The tool's program, without `.exe`.
    pub program: &'static str,
    /// The npm package that ships the tool. An application's copy from it wins over the CLI's, and
    /// its latest version names the latest release.
    pub npm: &'static str,
    pub release: Release,
    pub new_after: Option<NewAfter>,
    /// Run the application's commands, including `laravel dev`, through the tool.
    pub wrap: Option<Wrap>,
}

/// Called after `laravel new` creates an application, before the closing message, with the
/// application's directory and whether the developer is there to answer questions.
pub type NewAfter = fn(&Tool, &Path, bool) -> Result<()>;

/// Where the CLI downloads an extension from: a GitHub release with an archive per platform and a
/// file of SHA-256 checksums in `sha256sum`'s format.
pub struct Release {
    pub repository: &'static str,
    /// The release's tag for a version.
    pub tag: fn(&str) -> String,
    /// This platform's archive, or `None` when the tool isn't built for it.
    pub archive: Option<&'static str>,
    pub checksums: &'static str,
}

pub struct Wrap {
    /// Whether the application at this root runs through the tool.
    pub applies: fn(&Path) -> bool,
    /// The tool's arguments before the application's command.
    pub args: &'static [&'static str],
    /// Why the application runs through the tool, for the error when the tool is missing.
    pub reason: &'static str,
}

/// An extension's program, found where the CLI looks for it.
pub struct Tool {
    pub path: PathBuf,
    pub source: Source,
}

pub enum Source {
    /// The application's own copy, from the extension's npm package.
    Application,
    /// Installed by `laravel extension install`.
    Installed(manage::Installed),
    /// Found on `PATH`, such as from Homebrew.
    Path,
}

impl Tool {
    /// A command running the tool, which finds Rust and Go where their installers put them.
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.path);
        command.env("PATH", crate::toolchain::path());
        command
    }
}

pub fn find(name: &str) -> Option<&'static Extension> {
    REGISTRY.iter().find(|extension| extension.name == name)
}

impl Extension {
    /// The tool: the application's copy, then the one `laravel extension install` put in
    /// `~/.laravel/extensions`, then one on `PATH`.
    fn locate(&self, root: Option<&Path>) -> Result<Option<Tool>> {
        let tool = |path, source| Some(Tool { path, source });
        if let Some(path) = root.and_then(|root| self.application_copy(root)) {
            return Ok(tool(path, Source::Application));
        }
        if let Some(installed) = manage::installed(self)? {
            let path = manage::directory(self)?.join(format!("{}{}", self.program, std::env::consts::EXE_SUFFIX));
            if path.is_file() {
                return Ok(tool(path, Source::Installed(installed)));
            }
        }
        let program = format!("{}{}", self.program, std::env::consts::EXE_SUFFIX);
        let on_path = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .map(|directory| directory.join(&program))
            .find(|path| path.is_file());
        Ok(on_path.and_then(|path| tool(path, Source::Path)))
    }

    /// `node_modules/.bin/<program>`, when the extension's npm package installed it.
    fn application_copy(&self, root: &Path) -> Option<PathBuf> {
        let modules = root.join("node_modules");
        let manifest = std::fs::read(modules.join(self.npm).join("package.json")).ok()?;
        let manifest = serde_json::from_slice::<serde_json::Value>(&manifest).ok()?;
        let provides = match &manifest["bin"] {
            serde_json::Value::String(_) => self.npm == self.program,
            bin => bin.get(self.program).is_some(),
        };
        if manifest["name"] != self.npm || !provides {
            return None;
        }
        let shim = if cfg!(windows) { ".cmd" } else { "" };
        Some(modules.join(".bin").join(format!("{}{shim}", self.program))).filter(|path| path.is_file())
    }

    /// The tool, offering in a terminal to install it when it's missing.
    fn require(&self, root: Option<&Path>) -> Result<Tool> {
        if let Some(tool) = self.locate(root)? {
            return Ok(tool);
        }
        let interactive =
            std::io::stdin().is_terminal() && std::io::stderr().is_terminal() && agent::detect().is_none();
        let install = format!("laravel extension install {}", self.name);
        if !interactive {
            bail!("{} isn't installed; run `{install}`", self.title);
        }
        style::warn(format!("{} isn't installed.", self.title));
        if !prompt::confirm(&format!("Would you like to install {}?", self.title), true)? {
            bail!("{} isn't installed; run `{install}`", self.title);
        }
        manage::install(self, None)?;
        // The tool or the application writes the rest of the output.
        style::close();
        self.locate(root)?
            .with_context(|| format!("{} was installed but can't be found", self.title))
    }
}

/// Run `laravel <name> [args]`, from the application's root when there's an application.
pub fn run(extension: &'static Extension, args: Vec<OsString>) -> Result<ExitCode> {
    let project = Project::find(&std::env::current_dir()?)?;
    let root = project.as_ref().map(Project::root);
    let mut command = extension.require(root)?.command();
    command.args(args);
    if let Some(root) = root {
        command.current_dir(root);
    }
    crate::run::replace(command)
}

/// `command`, an application command or `laravel dev`, run through the extension that wraps the
/// application's commands, if one does. A missing tool fails rather than run the command without it.
pub fn wrap(project: &Project, command: Command) -> Result<Command> {
    let root = project.root();
    let Some((extension, wrap)) = REGISTRY
        .iter()
        .find_map(|extension| Some((extension, extension.wrap.as_ref()?)).filter(|(_, wrap)| (wrap.applies)(root)))
    else {
        return Ok(command);
    };
    let tool = extension.require(Some(root)).with_context(|| {
        format!(
            "this application's commands run through {} because {}",
            extension.title, wrap.reason
        )
    })?;
    let mut wrapped = tool.command();
    wrapped
        .args(wrap.args)
        .arg(command.get_program())
        .args(command.get_args());
    wrapped.current_dir(command.get_current_dir().unwrap_or(root));
    for (key, value) in command.get_envs() {
        match value {
            Some(value) => wrapped.env(key, value),
            None => wrapped.env_remove(key),
        };
    }
    Ok(wrapped)
}

/// Run each installed extension's `new_after` hook for the application `laravel new` created. A
/// hook that fails only warns, since the application is ready without it.
pub fn new_after(directory: &Path, interactive: bool) -> Result<()> {
    for extension in REGISTRY {
        let Some(hook) = extension.new_after else {
            continue;
        };
        let Ok(Some(tool)) = extension.locate(None) else {
            continue;
        };
        match hook(&tool, directory, interactive) {
            Err(error) if error.is::<prompt::Cancelled>() => return Err(error),
            Err(error) => style::warn(format!(
                "{} couldn't set up the application: {error:#}",
                extension.title
            )),
            Ok(()) => {}
        }
    }
    Ok(())
}
