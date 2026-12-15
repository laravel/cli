# Extensions

- [Introduction](#introduction)
- [What the CLI Provides](#what-the-cli-provides)
- [Managing Extensions](#managing-extensions)
- [Writing an Extension](#writing-an-extension)
    - [Environment](#environment)
    - [Example Programs](#example-programs)
- [Registering an Extension](#registering-an-extension)
    - [Node.js Packages](#nodejs-packages)
    - [Commands](#commands)
- [Developing Locally](#developing-locally)
- [Example: Laravel Cloud](#example-laravel-cloud)

<a name="introduction"></a>
## Introduction

Extensions are first-party tools that run as `laravel <name>`, such as `laravel cloud`. Each is a separate program in its own repository, written in any language, and published as a Node.js package. It shares no code with the CLI; the two talk through arguments, environment variables, and exit codes.

Only extensions in the CLI's registry can be installed.

<a name="what-the-cli-provides"></a>
## What the CLI Provides

Your program uses these from any language, with no CLI change:

| API | Gives |
| --- | --- |
| Arguments | `laravel <name> [args]` passes `[args]` |
| [`LARAVEL_CLI`](#environment) | The running `laravel`, and a sign the CLI ran you |
| [`LARAVEL_PROJECT_ROOT`, `LARAVEL_PROJECT_LANGUAGE`](#environment) | The application and its language |
| Exit codes | Yours becomes the CLI's; `130` means cancelled |

The registration may also add top-level [commands](#commands), such as `laravel deploy`. They're Rust functions in the CLI, so each needs a CLI release.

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

Extensions install into `~/.laravel/extensions/<name>`. `upgrade` skips pinned extensions, and `install` or `upgrade` reinstalls a copy whose program has gone missing.

The CLI runs the first copy it finds:

1. The program named by `LARAVEL_CLI_EXTENSION_<NAME>`
2. The application's own copy, from `node_modules`
3. The installed copy
4. The program on `PATH`

<a name="writing-an-extension"></a>
## Writing an Extension

`laravel <name> [args]` runs your program in its place with `[args]`, from the application's root. Your program prints and asks on its own, and should:

- Handle `--help`. `laravel help <name>` passes it.
- Print its version as the last word of `--version`: `Laravel Cloud 1.2.3`.
- When `LARAVEL_CLI` is set, call itself `laravel <name>` and never self-update.
- Take default answers without a terminal, and exit with `130` when the developer cancels a question.

<a name="environment"></a>
### Environment

| Variable | Value |
| --- | --- |
| `LARAVEL_CLI` | Path to the running `laravel` binary |
| `LARAVEL_PROJECT_ROOT` | The application's root, inside an application |
| `LARAVEL_PROJECT_LANGUAGE` | `php`, `rust`, or `go`, inside an application |

<a name="example-programs"></a>
### Example Programs

A complete extension in shell, published as a package's `bin`:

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
    node: "@laravel/cloud-cli",
    commands: &[/* `laravel deploy`, `laravel ship` */],
};
```

| Field | Description |
| --- | --- |
| `name` | The command, `laravel <name>` |
| `title` | Name in messages |
| `description` | Shown in `laravel help` and `laravel extension list` |
| `program` | The package's `bin`, without `.exe` or `.cmd` |
| `node` | The Node.js package that ships it, from npm's registry |
| `commands` | [Commands](#commands) it adds |

> [!WARNING]
> The CLI reserves `name` and every command name, so they hide application commands with the same name. `laravel -- <name>` still reaches the application's.

<a name="nodejs-packages"></a>
### Node.js Packages

`install` installs `<package>@<version>` with the first package manager it finds, in this order. The CLI picks the same way for new Rust and Go applications ([src/node.rs](../../src/node.rs)):

| Manager | Command |
| --- | --- |
| npm | `npm install --omit=dev <package>@<version>` |
| pnpm | `pnpm add --prod --ignore-workspace --config.node-linker=hoisted <package>@<version>` |
| Bun | `bun add --production <package>@<version>` |
| Yarn | `yarn add <package>@<version>`, with `node_modules` instead of Plug'n'Play |

```shell
LARAVEL_CLI_PACKAGE_MANAGER=pnpm laravel extension install cloud
```

The latest version comes from npm's registry, which `LARAVEL_CLI_NPM_REGISTRY` overrides. An application with the package in its `node_modules` runs that copy, through `node_modules/.bin`.

> [!NOTE]
> Yarn 4 refuses versions published in the last few days. Pin an older one, or use another manager.

<a name="commands"></a>
### Commands

Add top-level commands, such as Cloud's `laravel deploy`. `run` receives your program, the application when there is one, and the arguments:

```rust
commands: &[ExtensionCommand {
    name: "deploy",
    usage: "deploy [APPLICATION] [ENVIRONMENT]",
    description: "Deploy the application to Laravel Cloud",
    purpose: "deploy this application",
    run: |tool, project, args| {
        let mut cloud = tool.command_in(project);
        cloud.arg("deploy").args(args);
        super::launch(cloud)
    },
}],
```

| Helper | Does |
| --- | --- |
| `tool.command()` | A `Command` for your program, with `LARAVEL_CLI` set |
| `tool.command_in(project)` | The same, from the application's root with `LARAVEL_PROJECT_*` set, when there's an application |
| `launch(command)` | Run it in the CLI's place, exiting with its code |
| `project.root()`, `project.language()` | The application |

Without the extension, the command fails with its `purpose`, and inside an application, with how to reach the application's own command:

```text
Laravel Cloud isn't installed; run `laravel extension install cloud` to deploy this application, or `laravel -- deploy` for the application's own `deploy` command
```

<a name="developing-locally"></a>
## Developing Locally

Point the CLI at your build; it wins over every other copy:

```shell
export LARAVEL_CLI_EXTENSION_CLOUD=/path/to/cloud-cli/bin/run.js

laravel extension list
laravel deploy
```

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

When `LARAVEL_CLI` is set, an oclif `init` hook renames it, and hints name it through one helper:

```ts
export const cloud = (): string => (process.env.LARAVEL_CLI ? 'laravel cloud' : 'cloud')

export const init: Hook.Init = async function ({ config }) {
  if (!process.env.LARAVEL_CLI) {
    return
  }

  const loaded = config as Writable<typeof config, 'bin' | 'binAliases' | 'userAgent'>

  loaded.binAliases = [...(config.binAliases ?? []), config.bin]
  loaded.bin = cloud()
  loaded.userAgent = `Laravel Cloud ${config.version}`
}
```

```ts
throw new CloudError(`Not authenticated. Run \`${cloud()} auth\`.`)
```

Help, hints, and suggestions then say `laravel cloud`, `--version` prints `Laravel Cloud 0.8.15`, and `self-update` points at `laravel extension upgrade cloud`.
