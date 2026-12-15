//! Laravel Cloud's CLI, laravel/cloud-cli, deploys and manages applications on Laravel Cloud. Its
//! npm package, `@laravel/cloud-cli`, ships it as the `cloud` program: `laravel cloud <command>`
//! runs `cloud <command>`, and `laravel deploy` and `laravel ship` run `cloud deploy` and `cloud
//! ship`.

use super::{Extension, ExtensionCommand};

pub const EXTENSION: Extension = Extension {
    name: "cloud",
    title: "Laravel Cloud",
    description: "Deploy and manage the application on Laravel Cloud",
    program: "cloud",
    node: "@laravel/cloud-cli",
    commands: &[
        ExtensionCommand {
            name: "deploy",
            usage: "deploy [APPLICATION] [ENVIRONMENT]",
            description: "Deploy the application to Laravel Cloud",
            purpose: "deploy this application",
            run: |tool, project, args| {
                let mut cloud = tool.command_in(project);
                cloud.arg("deploy").args(args);
                super::launch(cloud)
            },
        },
        ExtensionCommand {
            name: "ship",
            usage: "ship",
            description: "Create the application on Laravel Cloud and deploy it",
            purpose: "ship this application",
            run: |tool, project, args| {
                let mut cloud = tool.command_in(project);
                cloud.arg("ship").args(args);
                super::launch(cloud)
            },
        },
    ],
};
