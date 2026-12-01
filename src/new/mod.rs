//! `laravel new`: ask which language to use, then hand off to that language's installer.

mod php;
mod starter;

use std::path::PathBuf;

use anyhow::{Result, bail};
use clap::Parser;

use crate::style::{self, Colors, Tone};
use crate::{prompt, update};

pub use starter::Stack;

/// Create a Laravel application.
#[derive(Parser)]
#[command(name = "laravel new")]
pub struct Options {
    /// The application's directory name
    name: Option<String>,
    /// Use Laravel for PHP without asking
    #[arg(long, conflicts_with_all = ["rust", "go"])]
    php: bool,
    /// Use Laravel for Rust without asking
    #[arg(long, conflicts_with = "go")]
    rust: bool,
    /// Use Laravel for Go without asking
    // Hidden until Laravel for Go launches, a day after Laravel for Rust. Unhide it, and add Go back to the
    // language prompt and its error message in `language`.
    #[arg(long, hide = true)]
    go: bool,
    #[command(flatten)]
    php_options: php::PhpOptions,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Language {
    Rust,
    Go,
    Php,
}

/// Create the application. `directory` holds the application's directory once it's known, for
/// agent mode's result.
pub fn run(mut options: Options, interactive: bool, agent: bool, directory: &mut Option<PathBuf>) -> Result<()> {
    if !agent {
        style::intro("New Laravel Application");
        update::check(interactive)?;
    }

    let language = language(&options, interactive)?;
    let name = match options.name.take() {
        Some(name) => name,
        None if interactive => prompt::text("What is the name of your project?", "E.g. example-app", {
            let force = options.php_options.force;
            move |name: &String| match language {
                Language::Php => php::invalid_name(
                    name,
                    &php::PhpOptions {
                        force,
                        ..Default::default()
                    },
                )
                .map_or(Ok(()), Err),
                _ => starter::invalid_name(name).map_or(Ok(()), Err),
            }
        })?,
        None => bail!("missing required argument `<NAME>`"),
    };

    match language {
        Language::Rust | Language::Go => {
            let stack = if language == Language::Rust {
                Stack::Rust
            } else {
                Stack::Go
            };
            *directory = Some(std::env::current_dir()?.join(&name));
            starter::create(&name, stack)?;
            let docs = match stack {
                Stack::Rust => "https://laravel.com/rust/docs",
                Stack::Go => "https://laravel.com/go/docs",
            };
            ready(
                &[
                    format!("cd {name}"),
                    "laravel migrate".to_owned(),
                    "laravel dev".to_owned(),
                ],
                "Check out the documentation:",
                docs,
            );
        }
        Language::Php => {
            if !options.php_options.force && php::installation_directory(&name)?.exists() {
                bail!("Application already exists!");
            }
            php::ask(&mut options.php_options, interactive)?;
            *directory = Some(php::installation_directory(&name)?);
            let steps = php::create(&name, &options.php_options, interactive)?;
            ready(&steps, "Check out our documentation:", "https://laravel.com/php/docs");
        }
    }
    Ok(())
}

/// The language from `--rust`, `--go`, `--php`, or a PHP-only option, or the one the developer picks.
fn language(options: &Options, interactive: bool) -> Result<Language> {
    let php_option = options.php_options.first_given();
    match (options.rust, options.go, options.php, php_option) {
        (true, _, _, Some(option)) | (_, true, _, Some(option)) => {
            bail!("the `{option}` option only applies to PHP applications")
        }
        (true, _, _, None) => Ok(Language::Rust),
        (_, true, _, None) => Ok(Language::Go),
        (_, _, true, _) | (_, _, _, Some(_)) => Ok(Language::Php),
        _ if !interactive => bail!("choose a language with `--php` or `--rust`"),
        _ => prompt::select(
            "Which language would you like to use?",
            &[(Language::Php, "PHP", ""), (Language::Rust, "Rust", "")],
            Language::Php,
        ),
    }
}

/// The installer's closing message: the steps to start developing, and where the docs are.
fn ready(steps: &[String], docs_label: &str, docs: &str) {
    let colors = Colors::stderr();
    let mut lines = vec!["You can start your local development using:".to_owned(), String::new()];
    lines.extend(
        steps
            .iter()
            .enumerate()
            .map(|(index, step)| format!("{}. {}", index + 1, Tone::Accent.paint(step, colors))),
    );
    lines.extend([
        String::new(),
        format!("{} {docs_label}", style::bold("New to Laravel?", colors)),
        Tone::Accent.paint(docs, colors),
        String::new(),
        style::bold("Build something amazing!", colors),
    ]);
    style::callout("Application ready", &lines);
}
