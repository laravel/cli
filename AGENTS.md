# Laravel CLI

This repository builds `laravel`, a single compiled binary that creates Laravel applications and runs their console commands. It supports three languages: Laravel for PHP, Laravel for Rust, and Laravel for Go. It replaces the classic `laravel/installer` Composer package. Users install it with `curl -fsSL https://laravel.com/install.sh | sh` (or `install.ps1` on Windows). laravel.com redirects those URLs to the installers attached to the latest GitHub release, and the installers put the binary in `~/.laravel/bin`.

It's one Rust crate, `laravel-cli`, not published to crates.io. Extensions live in their own repositories and share no code with it: they talk to the CLI through arguments, environment variables, and exit codes.

## What it does

- **`laravel new <name>`** asks which language to use (PHP, Rust, then Go), unless the user passes `--php`, `--rust`, or `--go`. Passing any PHP-only option, such as `--react` or `--database`, picks PHP.
    - **PHP** ([src/new/php.rs](src/new/php.rs)) is a port of laravel/installer's `NewCommand`. It asks the same questions, in the same order and under the same conditions, and runs the same installation steps through Composer, npm, Herd, and Valet. The Git and GitHub options, `--branch`, `--dev`, and pnpm/Bun/Yarn were left out on purpose; don't add them back. Only PHP asks about a database. When you change it, check the classic installer's source rather than writing from memory.
    - **Rust and Go** ([src/new/starter.rs](src/new/starter.rs)) download the latest stable release of the starter app (`laravel/rust` or `laravel/go`) over HTTPS, without Git credentials or a GitHub token. GitHub's `releases/latest` redirect names the tag, skipping drafts and prereleases, and the CLI extracts `archive/refs/tags/<tag>.tar.gz` with `curl` and `tar`. The starter's manifest already depends on the published framework (`laravel-rust` on crates.io, `go.laravel.com` on the Go module proxy), so the CLI only renames the Rust package. It then writes `.env` with a new key, installs its npm dependencies with the first of npm, pnpm, Bun, and Yarn that's installed, and compiles the app. With a manager other than npm, it points the starter's `npm run` scripts at that manager, gives Yarn a `node_modules` (`.yarnrc.yml`), and keeps only that manager's lockfile. When Rust or Go is missing, [src/toolchain.rs](src/toolchain.rs) offers in a terminal to install it (rustup for Rust, go.dev's checksummed archive into `~/.laravel/go` for Go), and every `cargo`, `go`, and `npm` the CLI runs also searches `~/.cargo/bin` and `~/.laravel/go/bin`, so a toolchain installed moments ago works before a new terminal. It never initializes a Git repository, for any language. A starter without a stable release fails with an error saying so.
    - Every language finishes with a boxed "Application ready" callout listing the next steps and a docs link (`https://laravel.com/{php,rust,go}/docs`). The box is a deliberate exception to the console style used everywhere else.
- **`laravel <command>`** inside an application ([src/project.rs](src/project.rs), [src/run.rs](src/run.rs)) finds the nearest application at or above the working directory and runs the command there:
    - In a Rust app (lib named `app` that depends on `laravel-rust`), it runs `cargo build` with Cargo's output captured, then execs the built binary. Compiler output appears only when the build fails, and a spinner appears only when the build takes longer than a second.
    - In a Go app (`go.mod` requires `go.laravel.com`), it does the same with `go build -o app`.
    - In a PHP app (`artisan` file plus `composer.json` requiring `laravel/framework`), it execs `php artisan <command>`.
    - `laravel dev` runs the `dev` script with the application's package manager, or `composer run dev` for PHP. [src/node.rs](src/node.rs) reads it from `packageManager` in `package.json`, or else the lockfile, preferring npm, then pnpm, Bun, and Yarn; a manager that isn't installed falls back to the first that is. The CLI reserves `new`, `dev`, `extension`, and the names of extensions and their commands, and `laravel -- <command>` reaches an application command with one of those names.
- **Agent mode** ([src/agent.rs](src/agent.rs)): when laravel/agent-detector's environment variables say a coding agent is running `laravel new`, the CLI asks no questions, logs progress to a file, and prints one JSON line with the result.
- **Install ping** ([src/new/mod.rs](src/new/mod.rs)): once `laravel new` has chosen a language and finished prompting, it sends a best-effort `GET` request to `https://laravel.com/new-install` (overridable via `LARAVEL_CLI_NEW_INSTALL_URL`) with `User-Agent: Laravel Installer`, `X-Language` (`php`, `rust`, or `go`), and `X-Agent` when a known coding agent is detected.
- **Star prompt** ([src/new/star.rs](src/new/star.rs)): in a terminal, after the application is created and before the "Application ready" callout, `laravel new` offers to star the starter app's GitHub repository (`laravel/rust`, `laravel/go`, `laravel/laravel`, the chosen Laravel starter kit, or a community kit given as a GitHub URL) through `gh`. It skips the question when `gh` is missing or signed out, the repository is already starred, or the developer declined that repository before (recorded in `~/.laravel/declined-stars`). Every `gh` call has a five-second limit, and failures never fail the installation.
- **Extensions** ([src/extension/](src/extension/mod.rs)): first-party tools that run as `laravel <name>`, each published as a Node.js package. Only tools listed in `REGISTRY` are extensions; there's no way to add one without changing the CLI. `laravel extension install|list|upgrade|remove` installs a tool's package (`node`) into `~/.laravel/extensions/<name>` with the first of npm, pnpm, Bun, and Yarn that's installed ([src/node.rs](src/node.rs); `LARAVEL_CLI_PACKAGE_MANAGER` picks one). It installs into a staging directory and moves the copy into place, keeping the old copy until the new one is there, and the next install cleans up after an interrupted one. The CLI uses the build that `LARAVEL_CLI_EXTENSION_<NAME>` names first, for developing an extension from its own repository, then an application's own copy of the package in `node_modules`, then the installed one, then one on `PATH`. An extension may add commands the CLI runs itself (`ExtensionCommand`), whose names the CLI reserves; a missing extension's error says how to install it, and inside an application, how to reach the application's own command. The CLI runs an extension's program in its place (`extension::launch`) with `LARAVEL_CLI`, `LARAVEL_PROJECT_ROOT`, and `LARAVEL_PROJECT_LANGUAGE`. A program prints and asks on its own, takes its defaults without a terminal, and exits with 130 when a question is cancelled. [docs/extensions/usage.md](docs/extensions/usage.md) documents the API for extension authors; keep it in step with [src/extension/mod.rs](src/extension/mod.rs).
- **Laravel Cloud** ([src/extension/cloud.rs](src/extension/cloud.rs)): laravel/cloud-cli, the npm package `@laravel/cloud-cli` with a `cloud` bin. `laravel cloud <command>` runs `cloud <command>`, and the extension's commands, `laravel deploy` and `laravel ship`, run `cloud deploy` and `cloud ship` from the application's root; without Cloud installed, they say to run `laravel extension install cloud`. When `LARAVEL_CLI` is set, the Cloud CLI names itself `laravel cloud`, prints `Laravel Cloud <version>` for `--version`, and skips oclif's npm update notice.
- **Update notice** ([src/update.rs](src/update.rs)): `laravel new` checks the same `releases/latest` redirect for laravel/cli-releases (cached in `~/.laravel/latest-version`) and offers to reinstall through laravel.com/install.sh.

[src/main.rs](src/main.rs) dispatches arguments and prints help. [args.rs](src/args.rs) parses with clap and rewords its errors, [prompt.rs](src/prompt.rs) holds the cliclack prompts and cancellation, [style.rs](src/style.rs) prints output that matches Laravel Rust's console palette (the CLI doesn't depend on the framework), and [process.rs](src/process.rs) replaces or waits on other programs.

`laravel new` opens with an animated banner ([src/style/banner.rs](src/style/banner.rs)). It plays the frames in `banner.bin` beside it, picking the drawing made for the terminal's cell shape, skips to the last frame on a keypress (Unix only), and swaps the running version into the "Laravel CLI" text. To change the artwork, run `python3 scripts/encode-banner.py <preview.sh>` on the designer's shell preview to rebuild `banner.bin`.

## Output style

Match the framework's console conventions. Messages are sentence-case status lines, errors have no `error:` prefix and put names in backticks, parser errors drop clap's tips, and colors follow `NO_COLOR`. Use the helpers in the shared `style.rs` (`info`, `success`, `warn`, `error`, `task`) rather than printing directly, in the CLI and in extensions alike.

## Developing

```shell
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt
```

`rust-toolchain.toml` pins the toolchain that release builds use. `rustfmt.toml` sets `max_width = 120`.

The tests in [tests/commands.rs](tests/commands.rs) run the real binary. The extension tests install a stand-in Cloud package with a stand-in npm. Tests that create applications serve starter releases and tag archives from a local HTTP server and point `LARAVEL_CLI_REPOSITORIES` at it instead of `https://github.com`. They also put a fake `npm` on `PATH` and use a temporary `HOME`. Go and PHP tests need `go` and `php` installed.

If you run the tests or the CLI from inside a coding agent, unset the agent's environment variables first (such as `env -u AI_AGENT -u CLAUDECODE cargo test`). Otherwise the CLI switches to agent mode and the tests that expect prompts or normal output fail.

## Releasing

Releases are built with [dist](https://opensource.axo.dev/cargo-dist/) (configured in `dist-workspace.toml`) for seven targets: macOS, Linux (gnu and musl), and Windows, on x86_64 and aarch64. To release:

1. Bump `version` in `Cargo.toml`, run `cargo build` to update `Cargo.lock`, and commit both as `Release X.Y.Z`.
2. Push `main`, then tag `vX.Y.Z` and push the tag.

`.github/workflows/release.yml` builds the binaries and creates the GitHub release with the CLI's archives, their checksums, and the CLI's shell and PowerShell installers (styled to match the CLI's spinner and status markers by [scripts/style-installers.py](scripts/style-installers.py)). Don't create the release by hand. Run `dist plan` to preview it.
