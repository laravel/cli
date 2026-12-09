//! Varlock (https://varlock.dev) validates the environment against `.env.schema` and keeps
//! sensitive values out of logs and AI tools. An application with `.env.schema` runs its commands
//! through `varlock run`, and `laravel new` offers to write the schema.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

use super::{Extension, Release, Tool, Wrap};
use crate::{prompt, run, style};

pub const EXTENSION: Extension = Extension {
    name: "varlock",
    title: "Varlock",
    description: "Validate the environment and keep secrets out of logs and AI tools",
    program: "varlock",
    npm: "varlock",
    release: Release {
        repository: "dmno-dev/varlock",
        tag,
        archive: archive(),
        checksums: "checksums.txt",
    },
    new_after: Some(new_after),
    wrap: Some(Wrap {
        applies: has_schema,
        args: &["run", "--"],
        reason: "it has `.env.schema`",
    }),
};

/// Varlock's repository releases several packages, each tagged with its name.
fn tag(version: &str) -> String {
    format!("varlock@{version}")
}

/// The archive Varlock publishes for the platform the CLI was built for.
const fn archive() -> Option<&'static str> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("varlock-macos-arm64.tar.gz")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("varlock-macos-x64.tar.gz")
    } else if cfg!(all(target_os = "linux", target_env = "musl", target_arch = "aarch64")) {
        Some("varlock-linux-musl-arm64.tar.gz")
    } else if cfg!(all(target_os = "linux", target_env = "musl", target_arch = "x86_64")) {
        Some("varlock-linux-musl-x64.tar.gz")
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some("varlock-linux-arm64.tar.gz")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("varlock-linux-x64.tar.gz")
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("varlock-win-x64.zip")
    } else {
        None
    }
}

fn has_schema(root: &Path) -> bool {
    root.join(".env.schema").is_file()
}

/// Offer Varlock for a new application that has no schema yet, then write one from `.env.example`
/// and check that Varlock loads the environment with it.
fn new_after(tool: &Tool, directory: &Path, interactive: bool) -> Result<()> {
    if !interactive || has_schema(directory) || !directory.join(".env.example").is_file() {
        return Ok(());
    }
    if !prompt::confirm("Would you like to manage the environment with Varlock?", true)? {
        return Ok(());
    }
    style::task("Writing `.env.schema`...", "`.env.schema` written", || {
        set_up(directory)
    })?;
    style::task(
        "Checking the environment with Varlock...",
        "Environment checked",
        || {
            let mut load = tool.command();
            load.arg("load").current_dir(directory);
            run::succeed(&mut load, "Varlock couldn't load the environment")
        },
    )
}

/// Write `.env.schema` from `.env.example`, comment out sensitive `null`s in `.env.example` and
/// `.env`, and ignore Varlock's local overrides.
fn set_up(directory: &Path) -> Result<()> {
    let read = |name: &str| {
        let path = directory.join(name);
        fs::read_to_string(&path).with_context(|| format!("couldn't read `{}`", path.display()))
    };
    let example = read(".env.example")?;
    fs::write(directory.join(".env.schema"), schema(&example))?;
    for name in [".env.example", ".env"] {
        if directory.join(name).is_file() {
            fs::write(directory.join(name), without_sensitive_nulls(&read(name)?))?;
        }
    }

    let gitignore = directory.join(".gitignore");
    if let Ok(mut ignored) = fs::read_to_string(&gitignore) {
        for pattern in [".env.local", ".env.*.local"] {
            if !ignored.lines().any(|line| line.trim() == pattern) {
                if !ignored.is_empty() && !ignored.ends_with('\n') {
                    ignored.push('\n');
                }
                ignored.push_str(pattern);
                ignored.push('\n');
            }
        }
        fs::write(&gitignore, ignored)?;
    }
    Ok(())
}

const HEADER: &str = "\
# This schema describes the application's environment variables for varlock.
# Laravel doesn't read this file. Varlock uses it to validate the environment
# and to keep sensitive values out of logs and AI tools.
# See https://varlock.dev/reference/item-decorators
#
# @defaultRequired=false
# @defaultSensitive=false
# ---
";

/// `.env.schema` for `example`, a `.env.example`. Every variable is declared in order, including
/// commented-out ones, which get no value. Secrets are `@sensitive` with no value, and other
/// values that read as a port, boolean, number, or URL get that type.
fn schema(example: &str) -> String {
    let mut lines: Vec<String> = HEADER.lines().map(str::to_owned).collect();
    lines.push(String::new());
    for line in example.lines() {
        let Some((key, value, commented)) = variable(line) else {
            if line.trim().is_empty() && lines.last().is_some_and(|last| !last.is_empty()) {
                lines.push(String::new());
            }
            continue;
        };
        if sensitive(key) {
            lines.push("# @sensitive".to_owned());
            lines.push(format!("{key}="));
            continue;
        }
        let kind = if key.ends_with("_PORT") {
            Some("port")
        } else if matches!(value, "true" | "false") {
            Some("boolean")
        } else if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
            Some("number")
        } else if value.starts_with("http://") || value.starts_with("https://") {
            Some("url")
        } else {
            None
        };
        if let Some(kind) = kind {
            lines.push(format!("# @type={kind}"));
        }
        lines.push(format!("{key}={}", if commented { "" } else { value }));
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines.join("\n") + "\n"
}

/// `env` with each sensitive variable set to `null` commented out, since a sensitive `null` makes
/// Varlock mask every `null` in output. Laravel's config already defaults them to `null`.
fn without_sensitive_nulls(env: &str) -> String {
    let mut lines: Vec<String> = env
        .lines()
        .map(|line| match variable(line) {
            Some((key, "null", false)) if sensitive(key) => format!("# {key}="),
            _ => line.to_owned(),
        })
        .collect();
    lines.push(String::new());
    lines.join("\n")
}

/// The variable a `.env` line sets, its raw value, and whether the line is commented out.
fn variable(line: &str) -> Option<(&str, &str, bool)> {
    let line = line.trim();
    let (line, commented) = match line.strip_prefix('#') {
        Some(rest) => (rest.trim_start(), true),
        None => (line, false),
    };
    let (key, value) = line.split_once('=')?;
    let valid = key.starts_with(|c: char| c.is_ascii_uppercase())
        && key
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_');
    valid.then_some((key, value.trim(), commented))
}

/// Secrets, by Laravel's naming: `APP_KEY`, `DB_PASSWORD`, `AWS_SECRET_ACCESS_KEY`, and so on.
/// `VITE_` variables reach the browser, so they're never secret.
fn sensitive(key: &str) -> bool {
    !key.starts_with("VITE_")
        && ["_KEY", "_SECRET", "_PASSWORD", "_TOKEN"]
            .iter()
            .any(|end| key.ends_with(end))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = include_str!("../../tests/fixtures/varlock/laravel.env.example");

    /// The schema and `.env.example` from laravel/laravel#6897, written by hand.
    #[test]
    fn writes_the_laravel_skeletons_schema_from_its_env_example() {
        assert_eq!(
            schema(EXAMPLE),
            include_str!("../../tests/fixtures/varlock/laravel.env.schema")
        );
        assert_eq!(
            without_sensitive_nulls(EXAMPLE),
            include_str!("../../tests/fixtures/varlock/laravel.env.example.varlock")
        );
    }

    #[test]
    fn keeps_set_secrets_and_browser_variables_as_they_are() {
        let env = "APP_KEY=base64:abc\nREDIS_PASSWORD=null\nVITE_REVERB_APP_KEY=null\n# MAIL_PASSWORD=null\n";
        assert_eq!(
            without_sensitive_nulls(env),
            "APP_KEY=base64:abc\n# REDIS_PASSWORD=\nVITE_REVERB_APP_KEY=null\n# MAIL_PASSWORD=null\n"
        );
    }
}
