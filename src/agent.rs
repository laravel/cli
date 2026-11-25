//! Agent mode, ported from laravel/installer and laravel/agent-detector. When a coding agent runs
//! `laravel new`, the CLI asks no questions, writes its progress to a log file, and prints one line
//! of JSON with the result.

use std::fs::File;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

/// Environment variables that coding agents set, in laravel/agent-detector's order.
const AGENT_VARIABLES: [&str; 34] = [
    "CURSOR_AGENT",
    "GROK_PLUGIN_ROOT",
    "GROK_PLUGIN_DATA",
    "QWEN_CODE",
    "GEMINI_CLI",
    "CODEX_SANDBOX",
    "CODEX_CI",
    "CODEX_THREAD_ID",
    "CODEX_SANDBOX_NETWORK_DISABLED",
    "AUGMENT_AGENT",
    "OPENCODE_CLIENT",
    "OPENCODE",
    "AMP_CURRENT_THREAD_ID",
    "CLAUDECODE",
    "CLAUDE_CODE",
    "REPL_ID",
    "COPILOT_MODEL",
    "COPILOT_ALLOW_ALL",
    "COPILOT_GITHUB_TOKEN",
    "COPILOT_CLI",
    "ANTIGRAVITY_AGENT",
    "ANTIGRAVITY_CLI_ALIAS",
    "PI_CODING_AGENT",
    "MATTERHORN_SESSION_ID",
    "JUNIE_DATA",
    "JUNIE_SHIM_PATH",
    "KIRO_AGENT_PATH",
    "KIMI_PLUGIN_ROOT",
    "CLINE_ACTIVE",
    "GOOSE_TERMINAL",
    "OPENCLAW_SHELL",
    "ZCODE_ENV",
    "CRUSH",
    "WINDSURF_CASCADE_TERMINAL",
];

/// Whether a coding agent is running the CLI.
pub fn detected() -> bool {
    let set = |name: &str| std::env::var_os(name).is_some();
    let equals = |name: &str, value: &str| std::env::var_os(name).is_some_and(|actual| actual == value);

    std::env::var("AI_AGENT").is_ok_and(|agent| !agent.trim().is_empty())
        || AGENT_VARIABLES.iter().any(|name| set(name))
        || (equals("TERM_PROGRAM", "zed") && equals("PAGER", "") && equals("GIT_PAGER", "cat"))
        || (equals("TERM_PROGRAM", "kiro") && !std::io::stdout().is_terminal())
        || (set("COPILOT_AGENT_SESSION_ID") && set("GITHUB_ACTIONS"))
        || (equals("HOME", "/home/jules") && equals("USER", "swebot"))
        || Path::new("/opt/.devin").exists()
}

/// The log an agent run writes its progress to, removed when the run succeeds.
pub struct Log {
    path: PathBuf,
}

impl Log {
    /// Open the log and send the CLI's messages to it.
    pub fn open() -> std::io::Result<Self> {
        let path = std::env::temp_dir().join(format!("laravel-cli-{}.log", std::process::id()));
        crate::style::log_to(File::create(&path)?);
        Ok(Self { path })
    }

    /// Print the result as one line of JSON on stdout, as laravel/installer does.
    pub fn finish(self, directory: Option<&Path>, result: &anyhow::Result<()>) {
        let mut payload = serde_json::Map::new();
        payload.insert("success".into(), result.is_ok().into());
        if let Some(directory) = directory {
            let name = directory.file_name().map(|name| name.to_string_lossy().into_owned());
            payload.insert("name".into(), name.into());
            payload.insert("directory".into(), directory.display().to_string().into());
        }
        match result {
            Ok(()) => {
                let _ = std::fs::remove_file(&self.path);
            }
            Err(error) => {
                payload.insert("error".into(), format!("{error:#}").into());
                payload.insert("log".into(), self.path.display().to_string().into());
                payload.insert("tail".into(), tail(&self.path).into());
            }
        }
        println!("{}", serde_json::Value::Object(payload));
    }
}

/// The log's last 50 lines.
fn tail(path: &Path) -> String {
    let contents = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<_> = contents.lines().collect();
    lines[lines.len().saturating_sub(50)..].join("\n")
}
