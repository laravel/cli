//! Parsing arguments with clap, with errors reworded in the CLI's style: no `error:` prefix, names in
//! backticks, and no tips.

use std::ffi::OsString;
use std::process::ExitCode;

/// `args` parsed as `T`, or the exit code after printing help, the version, or the error.
pub fn parse<T: clap::Parser>(args: impl IntoIterator<Item = OsString>) -> Result<T, ExitCode> {
    use clap::error::ErrorKind;

    let command = T::command().styles(crate::style::styles());
    let name = OsString::from(command.get_name());
    let matches = command.try_get_matches_from(std::iter::once(name).chain(args));
    match matches.and_then(|matches| T::from_arg_matches(&matches)) {
        Ok(parsed) => Ok(parsed),
        Err(error) if matches!(error.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) => {
            let _ = error.print();
            Err(ExitCode::SUCCESS)
        }
        Err(error) if error.kind() == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
            let _ = error.print();
            Err(ExitCode::from(2))
        }
        Err(error) => {
            crate::style::error(parser_message(&error));
            Err(ExitCode::from(2))
        }
    }
}

/// Clap's error with the framework's headlines: no `error:` prefix, names in backticks, and no tips.
fn parser_message(error: &clap::Error) -> String {
    use clap::error::{ContextKind, ContextValue, ErrorKind};

    let rendered = error.to_string();
    let mut paragraphs = rendered.strip_prefix("error: ").unwrap_or(&rendered).split("\n\n");
    let original = paragraphs.next().unwrap_or_default();
    let argument = |kind| match error.get(kind) {
        Some(ContextValue::String(value)) => Some(placeholderless(value)),
        _ => None,
    };
    let headline = match error.kind() {
        ErrorKind::UnknownArgument => {
            argument(ContextKind::InvalidArg).map(|argument| format!("unexpected argument `{argument}`"))
        }
        ErrorKind::MissingRequiredArgument => match error.get(ContextKind::InvalidArg) {
            Some(ContextValue::Strings(arguments)) if arguments.len() == 1 => Some(format!(
                "missing required argument `{}`",
                placeholderless(&arguments[0])
            )),
            Some(ContextValue::Strings(arguments)) => Some(format!(
                "missing required arguments:\n  {}",
                arguments
                    .iter()
                    .map(|argument| placeholderless(argument))
                    .collect::<Vec<_>>()
                    .join("\n  ")
            )),
            _ => None,
        },
        ErrorKind::InvalidSubcommand => match error.get(ContextKind::InvalidSubcommand) {
            Some(ContextValue::String(command)) => Some(format!("unrecognized command `{command}`")),
            _ => None,
        },
        ErrorKind::InvalidValue => {
            argument(ContextKind::InvalidArg).map(|argument| format!("argument `{argument}` requires a value"))
        }
        // Clap reports a repeated argument as a conflict with itself...
        ErrorKind::ArgumentConflict => match (error.get(ContextKind::InvalidArg), error.get(ContextKind::PriorArg)) {
            (Some(ContextValue::String(argument)), Some(ContextValue::String(prior))) if argument == prior => Some(
                format!("argument `{}` can't be used multiple times", placeholderless(argument)),
            ),
            (Some(ContextValue::String(argument)), Some(ContextValue::String(prior))) => Some(format!(
                "argument `{}` can't be used with `{}`",
                placeholderless(argument),
                placeholderless(prior)
            )),
            _ => None,
        },
        _ => None,
    };
    let normalized = headline.is_some();
    let paragraphs = paragraphs.skip_while(|paragraph| {
        normalized && !paragraph.starts_with("Usage:") && !paragraph.starts_with("For more information,")
    });
    std::iter::once(headline.unwrap_or_else(|| original.to_owned()))
        .chain(paragraphs.map(|paragraph| paragraph.replace("'--help'", "`--help`")))
        .filter(|paragraph| !paragraph.trim_start().starts_with("tip:"))
        .collect::<Vec<_>>()
        .join("\n\n")
        .trim_end()
        .to_owned()
}

/// An argument's name without its value placeholder: `--workspace`, not `--workspace <PATH>`.
fn placeholderless(argument: &str) -> String {
    match argument.strip_prefix('-') {
        Some(_) => argument.split([' ', '=']).next().unwrap_or(argument).to_owned(),
        None => format!("<{}>", argument.trim_matches(['[', ']', '<', '>', '.'])),
    }
}
