mod agent;
mod args;
mod extension;
mod new;
mod node;
mod process;
mod project;
mod prompt;
mod run;
mod style;
mod toolchain;
mod update;

use std::ffi::OsString;
use std::io::IsTerminal;
use std::process::ExitCode;

use anyhow::Result;
use args::parse;
use project::Project;
use style::{Colors, Tone};

const COMMANDS: [(&str, &str); 4] = [
    ("new <NAME>", "Create a Laravel application"),
    ("dev", "Start the application's development processes"),
    ("extension <COMMAND>", "Install, list, upgrade, or remove extensions"),
    ("<COMMAND>", "Run an application console command"),
];

const OPTIONS: [(&str, &str); 2] = [("-h, --help", "Print help"), ("-V, --version", "Print version")];

const EXAMPLES: [&str; 6] = [
    "laravel new example-app",
    "laravel extension list",
    "laravel route:list --json",
    "laravel help route:list",
    "laravel -- dev",
    "laravel -- --help",
];

fn main() -> ExitCode {
    let code = match run() {
        Ok(code) => code,
        Err(error) => {
            style::error(format!("{error:#}"));
            ExitCode::FAILURE
        }
    };
    style::close();
    code
}

/// The CLI help, laid out like the application's command listing.
fn help() -> String {
    let colors = Colors::stdout();
    let bold = |text: &str| match colors {
        Colors::Plain => text.to_owned(),
        _ => format!("\x1b[1m{text}\x1b[0m"),
    };
    // Options and literals in the accent, placeholders muted, as clap's help styles them...
    let syntax = |text: &str| {
        text.split(' ')
            .map(|word| {
                let (word, comma) = word.strip_suffix(',').map_or((word, ""), |word| (word, ","));
                let tone = if word.starts_with(['<', '[']) {
                    Tone::Muted
                } else {
                    Tone::Accent
                };
                format!("{}{comma}", tone.paint(word, colors))
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let rows = |rows: &[(&str, &str)]| {
        let width = rows.iter().map(|(syntax, _)| syntax.len()).max().unwrap_or_default();
        rows.iter()
            .map(|(name, description)| format!("  {}{}  {description}", syntax(name), " ".repeat(width - name.len())))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let examples = EXAMPLES.map(|example| format!("  {example}")).join("\n");
    let extensions: Vec<_> = extension::REGISTRY
        .iter()
        .flat_map(|extension| {
            std::iter::once((extension.name, extension.description)).chain(
                extension
                    .commands
                    .iter()
                    .map(|command| (command.usage, command.description)),
            )
        })
        .collect();
    let extensions = if extensions.is_empty() {
        String::new()
    } else {
        format!("{}\n{}\n\n", bold("Extensions:"), rows(&extensions))
    };

    format!(
        "Laravel CLI\n\n\
         {} {} {}\n\n\
         {}\n{}\n\n\
         {extensions}\
         {}\n{}\n\n\
         {}\n{examples}\n\n\
         Run application commands from the project directory or any of its subdirectories.\n\
         Use `--` to run an application command whose name this CLI reserves, such as `dev`, `deploy`, or `--help`.",
        bold("Usage:"),
        Tone::Accent.paint("laravel", colors),
        syntax("<COMMAND> [ARGS]..."),
        bold("Commands:"),
        rows(&COMMANDS),
        bold("Options:"),
        rows(&OPTIONS),
        bold("Examples:"),
    )
}

/// Run the CLI's own command, an extension, or the application's command.
fn run() -> Result<ExitCode> {
    style::install_theme();
    let mut args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match args.first().and_then(|arg| arg.to_str()) {
        None if args.is_empty() => {
            println!("{}", help());
            return Ok(ExitCode::SUCCESS);
        }
        Some("--help" | "-h") => {
            println!("{}", help());
            return Ok(ExitCode::SUCCESS);
        }
        Some("--version" | "-V") => {
            println!("Laravel CLI {}", env!("CARGO_PKG_VERSION"));
            return Ok(ExitCode::SUCCESS);
        }
        Some("new") => {
            let options = match parse::<new::Options>(args.into_iter().skip(1)) {
                Ok(options) => options,
                Err(code) => return Ok(code),
            };
            let mut directory = None;
            if let Some(detected) = agent::detect() {
                // Agents get no questions, a log file, and one line of JSON with the result...
                let log = agent::Log::open()?;
                let result = new::run(options, false, Some(detected), &mut directory);
                let code = if result.is_ok() {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                };
                log.finish(directory.as_deref(), &result);
                return Ok(code);
            }
            let interactive = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
            return match new::run(options, interactive, None, &mut directory) {
                Ok(()) => Ok(ExitCode::SUCCESS),
                // The cancelled prompt already says so.
                Err(error) if error.is::<prompt::Cancelled>() => Ok(ExitCode::FAILURE),
                Err(error) => Err(error),
            };
        }
        Some("extension") => return extension::manage(args.into_iter().skip(1)),
        _ => {}
    }
    let help = args[0] == "help" && args.len() == 2;
    if help && args[1] == "extension" {
        return extension::manage([OsString::from("--help")]);
    }
    // An extension or a command one adds, or `help` and one of those, runs it...
    if let Some(entry) = args[usize::from(help)].to_str().and_then(extension::entry) {
        let args = if help { vec!["--help".into()] } else { args.split_off(1) };
        return extension::run(entry, args, help);
    }

    let project = Project::require(&std::env::current_dir()?)?;
    if args.first().is_some_and(|arg| arg == "dev") {
        if args.len() > 1 {
            anyhow::bail!("the `dev` command takes no arguments; run application commands with `laravel -- dev`");
        }
        return run::dev(&project);
    }
    if args.first().is_some_and(|arg| arg == "--") {
        args.remove(0);
    }
    run::command(&project, args)
}
