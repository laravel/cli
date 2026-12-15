//! Reading and editing `.env` files, line by line, keeping the lines nothing replaces.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use base64::Engine;

/// `contents` with each line `replace` returns a replacement for replaced, keeping a final newline.
pub fn replace_lines(contents: &str, mut replace: impl FnMut(&str) -> Option<String>) -> String {
    let mut updated = contents
        .lines()
        .map(|line| replace(line).unwrap_or_else(|| line.to_owned()))
        .collect::<Vec<_>>()
        .join("\n");
    if contents.ends_with('\n') {
        updated.push('\n');
    }
    updated
}

/// Replace lines of `file` in place, as [`replace_lines`] does.
pub fn edit(file: &Path, replace: impl FnMut(&str) -> Option<String>) -> Result<()> {
    let contents = fs::read_to_string(file).with_context(|| format!("couldn't read `{}`", file.display()))?;
    fs::write(file, replace_lines(&contents, replace)).with_context(|| format!("couldn't write `{}`", file.display()))
}

/// A new application key, in the form `key:generate` writes.
pub fn key() -> Result<String> {
    let mut key = [0; 32];
    getrandom::fill(&mut key).map_err(|error| anyhow::anyhow!("couldn't generate an application key: {error}"))?;
    Ok(format!(
        "base64:{}",
        base64::engine::general_purpose::STANDARD.encode(key)
    ))
}

/// `contents` with a new key in its first empty `APP_KEY=` line, or in a line added at the end.
pub fn with_key(contents: &str) -> Result<String> {
    let line = format!("APP_KEY={}", key()?);
    let mut replaced = false;
    let mut env = replace_lines(contents, |existing| {
        (existing == "APP_KEY=" && !replaced).then(|| {
            replaced = true;
            line.clone()
        })
    });
    if !replaced {
        if !env.is_empty() && !env.ends_with('\n') {
            env.push('\n');
        }
        env.push_str(&line);
        env.push('\n');
    }
    Ok(env)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_only_an_empty_key() {
        let env = with_key("APP_NAME=Laravel\nAPP_KEY=\n").unwrap();
        assert!(env.starts_with("APP_NAME=Laravel\nAPP_KEY=base64:"), "{env}");
        assert!(env.ends_with('\n'));
        let appended = with_key("APP_NAME=Laravel").unwrap();
        assert!(appended.starts_with("APP_NAME=Laravel\nAPP_KEY=base64:"), "{appended}");
    }
}
