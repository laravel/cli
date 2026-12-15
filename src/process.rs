//! Running another program in this one's place.

use std::process::{Command, ExitCode};

use anyhow::{Context, Result};

/// Replace this process with `command` on Unix, preserving terminal and signal handling. Windows
/// waits for it instead. `failure` explains a command that couldn't start.
pub fn replace(mut command: Command, failure: &str) -> Result<ExitCode> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(command.exec()).context(failure.to_owned())
    }
    #[cfg(not(unix))]
    {
        let status = command.status().context(failure.to_owned())?;
        Ok(ExitCode::from(
            status.code().and_then(|code| u8::try_from(code).ok()).unwrap_or(1),
        ))
    }
}
