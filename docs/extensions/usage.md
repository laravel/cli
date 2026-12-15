# Extensions

- [Introduction](#introduction)
- [What the CLI Provides](#what-the-cli-provides)
    - [To the Program](#to-the-program)
    - [To the Registration](#to-the-registration)
- [Managing Extensions](#managing-extensions)
- [Writing an Extension](#writing-an-extension)
    - [Environment](#environment)
    - [Example Programs](#example-programs)
- [Registering an Extension](#registering-an-extension)
    - [GitHub Releases](#github-releases)
    - [Node.js Packages](#nodejs-packages)
- [Hooks](#hooks)
    - [Helpers](#helpers)
    - [Commands](#commands)
    - [Wrapping Commands](#wrapping-commands)
    - [Taking Over Commands](#taking-over-commands)
    - [New Applications](#new-applications)
    - [Minimum Versions](#minimum-versions)
- [Releasing](#releasing)
- [Developing Locally](#developing-locally)
- [Example: Laravel Cloud](#example-laravel-cloud)

<a name="introduction"></a>
## Introduction

Extensions are first-party tools that run as `laravel <name>`, such as `laravel cloud`. Each is a separate program in its own repository, written in any language. It shares no code with the CLI; the two talk through arguments, environment variables, and exit codes.

Only extensions in the CLI's registry can be installed.

<a name="what-the-cli-provides"></a>
## What the CLI Provides

<a name="to-the-program"></a>
### To the Program

Your program uses these from any language, with no CLI change:

| API | Gives |
| --- | --- |
| Arguments | `laravel <name> [args]` passes `[args]` |
| [`LARAVEL_CLI`](#environment) | The running `laravel`, and a sign the CLI ran you |
| [`LARAVEL_PROJECT_ROOT`, `LARAVEL_PROJECT_LANGUAGE`](#environment) | The application and its language |
| Exit codes | Yours becomes the CLI's; `130` means cancelled |

<a name="to-the-registration"></a>
### To the Registration

[Hooks](#hooks) are Rust functions in the CLI's registration, so they're written in Rust whatever your program's language, and each needs a CLI release. All are optional:

| Hook | The CLI calls it | Receives | Returns | Used by |
| --- | --- | --- | --- | --- |
| [`commands`](#commands) | For `laravel <command> [args]` | `&Tool`, args | Exit code | Cloud: `deploy`, `ship` |
| [`takeover`](#taking-over-commands) | Before every app command and `laravel dev`, when `applies(root)` | The command's args, or `None` for `dev` | Your program's args | None yet |
| [`wrap`](#wrapping-commands) | Before every app command and `laravel dev`, when `applies(root)` and nothing took over | `&Tool`, `&Project`, `&mut Command` | Args before the command | None yet |
| [`new.ask`](#new-applications) | During `laravel new`, once the language and questions are settled, if you're installed | `&Tool`, language, interactive | `Some(args)` to accept | None yet |
| [`new.setup`](#new-applications) | During `laravel new`, once the app exists | `&Tool`, `&Project`, args, steps | `()` | None yet |
| [`require_version`](#minimum-versions) | When a hook calls it | Minimum, purpose | Error when older | None yet |

<a name="managing-extensions"></a>
## Managing Extensions

```shell
laravel extension install cloud
laravel extension install cloud --pin=1.2.0
laravel extension list
laravel extension upgrade
laravel extension upgrade cloud
laravel extension remove cloud
```

Extensions install into `~/.laravel/extensions/<name>`, either from a GitHub release archive checked against its SHA-256 checksum, or with a Node.js package manager. Pinned extensions are skipped by `upgrade`.

The CLI runs the first copy it finds:

1. The program named by `LARAVEL_CLI_EXTENSION_<NAME>`
2. The application's own copy, from its Node.js package
3. The installed copy
4. The program on `PATH`

<a name="writing-an-extension"></a>
## Writing an Extension

`laravel <name> [args]` runs your program in its place with `[args]`, from the application's root. Your program prints and asks on its own, and should:

- Handle `--help`. `laravel help <name>` passes it.
- Print its version as the last word of `--version`: `Laravel Cloud 1.2.3`.
- When `LARAVEL_CLI` is set, call itself `laravel <name>` and never self-update.
- Take default answers without a terminal, and exit with `130` when the developer cancels a question.
- Find any data files, such as stubs, beside its own binary.

<a name="environment"></a>
### Environment

| Variable | Value |
| --- | --- |
| `LARAVEL_CLI` | Path to the running `laravel` binary |
| `LARAVEL_PROJECT_ROOT` | The application's root, inside an application |
| `LARAVEL_PROJECT_LANGUAGE` | `php`, `rust`, or `go`, inside an application |

<a name="example-programs"></a>
### Example Programs

A complete extension in shell:

```shell
#!/bin/sh
case "$1" in
    --version) echo "Laravel Hello 1.0.0"; exit ;;
    --help) echo "Usage: laravel hello [NAME]"; exit ;;
esac

echo "Hello, ${1:-world}, from ${LARAVEL_PROJECT_ROOT:-outside an application}."
```

The same in Node.js:

```js
#!/usr/bin/env node
const [name = 'world'] = process.argv.slice(2)
const root = process.env.LARAVEL_PROJECT_ROOT ?? 'outside an application'

console.log(`Hello, ${name}, from ${root}.`)
```

<a name="registering-an-extension"></a>
## Registering an Extension

Add a file to [`src/extension`](../../src/extension) and list it in `REGISTRY` in [`src/extension/mod.rs`](../../src/extension/mod.rs):

```rust
pub static REGISTRY: &[Extension] = &[cloud::EXTENSION];
```

```rust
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
    commands: &[/* `laravel deploy`, `laravel ship` */],
};
```

| Field | Description |
| --- | --- |
| `name` | The command, `laravel <name>`. Reserved; `laravel -- <name>` reaches an app command. |
| `title` | Name in messages |
| `description` | Shown in `laravel help` and `laravel extension list` |
| `program` | Binary name, without `.exe` |
| `node` | Node.js package that ships it, from npm's registry |
| `release` | GitHub releases that ship it, or `None` for a Node.js package only |
| `new`, `wrap`, `takeover`, `commands` | [Hooks](#hooks) |

> [!NOTE]
> The registration ships with the CLI, so a new extension or hook needs a CLI release.

<a name="github-releases"></a>
### GitHub Releases

For compiled programs:

```rust
release: Some(Release {
    repository: "laravel/example-extension",
    tag: |version| format!("v{version}"),
    archive: archive(),
    checksums: |archive| format!("{archive}.sha256"),
}),
```

The CLI downloads `releases/download/<tag>/<archive>` and its checksums file. The archive is a `.tar.xz` or `.tar.gz` (`.zip` on Windows) holding the program at its root or in one top-level folder. Pick it per target with `cfg!`:

```rust
const fn archive() -> Option<&'static str> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("laravel-example-aarch64-apple-darwin.tar.xz")
    } else if cfg!(all(windows, target_arch = "x86_64")) {
        Some("laravel-example-x86_64-pc-windows-msvc.zip")
    } else {
        None
    }
}
```

<a name="nodejs-packages"></a>
### Node.js Packages

For Node.js programs, set `node` and leave `release` as `None`:

```rust
program: "cloud",
node: Some("@laravel/cloud-cli"),
release: None,
```

`install` installs `<package>@<version>` with the first package manager it finds, in this order, and runs the package's `bin`. The CLI picks the same way for new Rust and Go applications ([src/node.rs](../../src/node.rs)):

| Manager | Command |
| --- | --- |
| npm | `npm install --omit=dev <package>@<version>` |
| pnpm | `pnpm add --prod <package>@<version>` |
| Bun | `bun add --production <package>@<version>` |
| Yarn | `yarn add <package>@<version>`, with `node_modules` instead of Plug'n'Play |

```shell
LARAVEL_CLI_PACKAGE_MANAGER=pnpm laravel extension install cloud
```

The latest version comes from npm's registry (`LARAVEL_CLI_NPM_REGISTRY` overrides it). An application that lists the package in `package.json` runs its own copy from `node_modules/.bin`. Its package manager comes from `packageManager` in `package.json`, or else its lockfile; with several lockfiles, npm wins, then pnpm, Bun, and Yarn.

> [!NOTE]
> Yarn 4 refuses versions published in the last few days. Pin an older one, or use another manager.

<a name="hooks"></a>
## Hooks

Hooks are Rust functions that run inside the CLI. Each receives a `Tool`: your program, where the CLI found it.

<a name="helpers"></a>
### Helpers

| Helper | Does |
| --- | --- |
| `tool.command()` | A `Command` for your program, with `LARAVEL_CLI` set |
| `tool.command_for(&project)` | The same, from the app's root, with `LARAVEL_PROJECT_*` set |
| `tool.version()` | Your program's version |
| `tool.require_version(minimum, purpose)` | Fail unless at least `minimum` |
| `tool.source` | Where it was found: `Local`, `Application`, `Installed`, or `Path` |
| `launch(command)` | Run it in the CLI's place, exiting with its code |
| `style::info`, `success`, `warn`, `error`, `task` | Print in the CLI's style |
| `prompt::confirm`, `select`, `text` | Ask from Rust, such as in `new.ask` |
| `prompt::Cancelled` | Return it to cancel, such as when your program exits with `130` |
| `project.root()`, `project.language()` | The application |

<a name="commands"></a>
### Commands

Add top-level commands, such as Cloud's `laravel deploy`:

```rust
commands: &[ExtensionCommand {
    name: "deploy",
    usage: "deploy [APPLICATION] [ENVIRONMENT]",
    description: "Deploy the application to Laravel Cloud",
    purpose: "deploy this application",
    run: |tool, args| {
        let mut command = tool.command();
        command.arg("deploy").args(args);
        super::launch(command)
    },
}],
```

Without the extension, the command fails with its `purpose`:

```text
Laravel Cloud isn't installed; run `laravel extension install cloud` to deploy this application
```

> [!WARNING]
> Command names shadow application commands of the same name.

<a name="wrapping-commands"></a>
### Wrapping Commands

Run every application command through your program, as `<program> <args> <command>`:

```rust
wrap: Some(Wrap {
    applies: |root| root.join(".env.schema").is_file(),
    prepare: |tool, project, command| {
        command.env("SECRETS_PATH", project.root().join(".env.schema"));
        Ok(vec!["run".into(), "--".into()])
    },
    reason: "it has a `.env.schema` file",
}),
```

`applies` runs before every command, so keep it fast. `reason` explains the error when your program is missing.

<a name="taking-over-commands"></a>
### Taking Over Commands

Run your program instead of the application's commands. `args` receives the command's arguments, or `None` for `laravel dev`:

```rust
takeover: Some(Takeover {
    applies: |root| std::fs::read_to_string(root.join("compose.yaml"))
        .is_ok_and(|compose| compose.contains("x-laravel-example: true")),
    args: |args| match args {
        Some(args) => ["cli".into(), "--".into()].into_iter().chain(args.iter().cloned()).collect(),
        None => vec!["dev".into()],
    },
}),
```

> [!NOTE]
> If your program runs the CLI again, such as in a container, make `applies` return `false` there, such as by setting an environment variable inside it.

<a name="new-applications"></a>
### New Applications

Offer to run the application `laravel new` is creating:

```rust
new: Some(New { ask, setup }),

fn ask(tool: &Tool, language: &str, interactive: bool) -> Result<Option<Vec<OsString>>> {
    if !interactive || !prompt::confirm("Run the application in Docker?", false)? {
        return Ok(None);
    }

    Ok(Some(vec!["install".into()]))
}

fn setup(tool: &Tool, project: &Project, args: &[OsString], steps: &[Step]) -> Result<()> {
    let status = tool.command_for(project).args(args).status()?;

    // Then run each step's `command` in your environment...

    Ok(())
}
```

Once accepted, Rust and Go skip installing toolchains on the host. `steps` are the commands that finish the app, such as `npm install` and migrating. Return `prompt::Cancelled` when your program exits with `130`.

<a name="minimum-versions"></a>
### Minimum Versions

```rust
tool.require_version("1.4.0", "Loading secrets")?;
```

```text
Loading secrets needs Laravel Cloud 1.4.0 or later, but `.../cloud` is 1.2.0; run `laravel extension install cloud`
```

<a name="releasing"></a>
## Releasing

Node.js packages publish to npm as usual. For Rust programs, [dist](https://opensource.axo.dev/cargo-dist/) builds the archives and checksums:

```toml
# Cargo.toml
[package.metadata.dist]
dist = true
include = ["runtimes", "stubs"]
```

```toml
# dist-workspace.toml
[workspace]
members = ["cargo:."]

[dist]
cargo-dist-version = "0.34.0"
ci = "github"
installers = []
targets = ["aarch64-apple-darwin", "x86_64-apple-darwin", "aarch64-unknown-linux-gnu", "x86_64-unknown-linux-gnu", "x86_64-unknown-linux-musl", "aarch64-pc-windows-msvc", "x86_64-pc-windows-msvc"]
```

Run `dist init` once, then push a `vX.Y.Z` tag.

<a name="developing-locally"></a>
## Developing Locally

Point the CLI at your build; it wins over every other copy:

```shell
export LARAVEL_CLI_EXTENSION_CLOUD=/path/to/cloud-cli/bin/run.js

laravel extension list
laravel deploy
```

Use `LARAVEL_CLI_REPOSITORIES` to serve releases from a local server instead of GitHub.

> [!WARNING]
> Inside a coding agent, unset its variables first, such as `env -u AI_AGENT -u CLAUDECODE cargo test`, or the CLI switches to agent mode.

<a name="example-laravel-cloud"></a>
## Example: Laravel Cloud

The Cloud CLI is the Node.js package `@laravel/cloud-cli`, registered [above](#registering-an-extension), with [`deploy` and `ship` commands](#commands):

```shell
laravel extension install cloud
laravel cloud auth
laravel ship                # runs `cloud ship`: create the app on Cloud, then deploy
laravel deploy              # runs `cloud deploy`
```

When `LARAVEL_CLI` is set, an oclif `init` hook renames it:

```ts
export const init: Hook.Init = async function ({ config }) {
  if (!process.env.LARAVEL_CLI) {
    return
  }

  const loaded = config as Writable<typeof config, 'bin' | 'binAliases' | 'userAgent'>

  loaded.binAliases = [...(config.binAliases ?? []), config.bin]
  loaded.bin = 'laravel cloud'
  loaded.userAgent = `Laravel Cloud ${config.version}`
}
```

Help and suggestions now say `laravel cloud`, and `--version` prints `Laravel Cloud 0.8.13`. `bin/run.js` also sets `CLOUD_SKIP_NEW_VERSION_CHECK`, since the CLI handles upgrades.
