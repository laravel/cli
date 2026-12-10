//! Offer to star the starter app's GitHub repository through the GitHub CLI, when it's installed
//! and signed in and the developer hasn't starred the repository yet.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::{prompt, style};

/// Ask to star `repository` (such as `laravel/rust`), unless the developer starred it already or
/// declined before. Problems reaching GitHub skip the question rather than fail the installation.
pub fn offer(repository: &str) -> Result<()> {
    let mut declined = declined();
    if declined.iter().any(|declined| declined == repository)
        || !gh(&["auth", "status"])
        || gh(&["api", &format!("user/starred/{repository}")])
    {
        return Ok(());
    }
    if !prompt::confirm(&format!("Would you like to star {repository} on GitHub?"), true)? {
        if let Some(path) = declined_path() {
            declined.push(repository.to_owned());
            let _ = fs::create_dir_all(path.parent().unwrap_or(&path));
            let _ = fs::write(path, declined.join("\n") + "\n");
        }
        return Ok(());
    }
    if gh(&["api", "--method", "PUT", &format!("user/starred/{repository}")]) {
        style::success(format!("Starred `{repository}`. Thank you!"));
    } else {
        style::warn(format!("Couldn't star `{repository}`"));
    }
    Ok(())
}

/// The repositories the developer chose not to star.
fn declined() -> Vec<String> {
    declined_path()
        .and_then(|path| fs::read_to_string(path).ok())
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn declined_path() -> Option<PathBuf> {
    Some(std::env::home_dir()?.join(".laravel/declined-stars"))
}

/// Whether `gh` with `arguments` succeeds within five seconds.
fn gh(arguments: &[&str]) -> bool {
    let Ok(mut child) = Command::new("gh")
        .args(arguments)
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(_) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    false
}
