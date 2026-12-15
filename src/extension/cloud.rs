//! Laravel Cloud's CLI, laravel/cloud-cli, deploys and manages applications on Laravel Cloud. It's a
//! Node.js program its npm package ships, `@laravel/cloud-cli`, so `laravel extension install cloud`
//! installs it with npm, and an application that depends on the package runs its own copy. It runs
//! nothing locally, so it hooks into nothing: `laravel cloud <command>` runs `cloud <command>`, and
//! `laravel deploy` and `laravel ship` run `cloud deploy` and `cloud ship`.

use std::ffi::OsString;
use std::process::ExitCode;

use anyhow::Result;

use super::{Extension, ExtensionCommand, Tool};
use crate::project::Project;

pub const EXTENSION: Extension = Extension {
    name: "cloud",
    title: "Laravel Cloud",
    description: "Deploy and manage the application on Laravel Cloud",
    program: "cloud",
    node: Some("@laravel/cloud-cli"),
    release: None,
    new: None,
    wrap: None,
    takeover: None,
    commands: &[
        ExtensionCommand {
            name: "deploy",
            usage: "deploy [APPLICATION] [ENVIRONMENT]",
            description: "Deploy the application to Laravel Cloud",
            purpose: "deploy this application",
            run: |tool, args| cloud(tool, "deploy", args),
        },
        ExtensionCommand {
            name: "ship",
            usage: "ship",
            description: "Create the application on Laravel Cloud and deploy it",
            purpose: "ship this application",
            run: |tool, args| cloud(tool, "ship", args),
        },
    ],
};

/// `cloud <command>`, from the application's root when there's an application, as `laravel cloud
/// <command>` runs it.
fn cloud(tool: &Tool, command: &str, args: Vec<OsString>) -> Result<ExitCode> {
    let mut cloud = match Project::find(&std::env::current_dir()?)? {
        Some(project) => tool.command_for(&project),
        None => tool.command(),
    };
    cloud.arg(command).args(args);
    super::launch(cloud)
}
