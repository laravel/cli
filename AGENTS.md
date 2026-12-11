# Laravel CLI

This repository builds `laravel`, a single compiled binary that creates Laravel applications and runs their console commands. It supports three languages: Laravel for PHP, Laravel for Rust, and Laravel for Go. It replaces the classic `laravel/installer` Composer package. Users install it with `curl -fsSL https://laravel.com/install.sh | sh` (or `install.ps1` on Windows). laravel.com redirects those URLs to the installers attached to the latest GitHub release, and the installers put the binary in `~/.laravel/bin`. dist generates the installers and can't run custom logic, so `release.yml` runs [scripts/add-pre-install.sh](scripts/add-pre-install.sh) to insert [scripts/pre-install.sh](scripts/pre-install.sh) into the shell installer: it stops before installing when the terminal runs Laravel Herd's `laravel`, which Herd keeps up to date, or another `laravel` that isn't the Laravel CLI, such as the Composer-based installer's, and says what to do.

The crate is `laravel-cli`, the binary is `laravel`, and it's written in Rust. It isn't published to crates.io.

## What it does

- **`laravel new <name>`** asks which language to use (PHP, Rust, then Go), unless the user passes `--php`, `--rust`, or `--go`. Passing any PHP-only option, such as `--react` or `--database`, picks PHP.
    - **PHP** ([src/new/php.rs](src/new/php.rs)) is a port of laravel/installer's `NewCommand`. It asks the same questions, in the same order and under the same conditions, and runs the same installation steps through Composer, npm, Herd, and Valet. The Git and GitHub options, `--branch`, `--dev`, and pnpm/Bun/Yarn were left out on purpose; don't add them back. Only PHP asks about a database. When you change it, check the classic installer's source rather than writing from memory.
    - **Rust and Go** ([src/new/starter.rs](src/new/starter.rs)) download the latest stable release of the starter app (`laravel/rust` or `laravel/go`) over HTTPS, without Git credentials or a GitHub token. GitHub's `releases/latest` redirect names the tag, skipping drafts and prereleases, and the CLI extracts `archive/refs/tags/<tag>.tar.gz` with `curl` and `tar`. The starter's manifest already depends on the published framework (`laravel-rust` on crates.io, `go.laravel.com` on the Go module proxy), so the CLI only renames the Rust package. It then writes `.env` with a new key, runs `npm install`, and compiles the app. When Rust or Go is missing, [src/toolchain.rs](src/toolchain.rs) offers in a terminal to install it (rustup for Rust, go.dev's checksummed archive into `~/.laravel/go` for Go), and every `cargo`, `go`, and `npm` the CLI runs also searches `~/.cargo/bin` and `~/.laravel/go/bin`, so a toolchain installed moments ago works before a new terminal. It never initializes a Git repository, for any language. A starter without a stable release fails with an error saying so.
    - Every language finishes with a boxed "Application ready" callout listing the next steps and a docs link (`https://laravel.com/{php,rust,go}/docs`). The box is a deliberate exception to the console style used everywhere else.
- **`laravel <command>`** inside an application ([src/project.rs](src/project.rs), [src/run.rs](src/run.rs)) finds the nearest application at or above the working directory and runs the command there:
    - In a Rust app (lib named `app` that depends on `laravel-rust`), it runs `cargo build` with Cargo's output captured, then execs the built binary. Compiler output appears only when the build fails, and a spinner appears only when the build takes longer than a second.
    - In a Go app (`go.mod` requires `go.laravel.com`), it does the same with `go build -o app`.
    - In a PHP app (`artisan` file plus `composer.json` requiring `laravel/framework`), it execs `php artisan <command>`.
    - `laravel dev` runs `npm run dev`, or `composer run dev` for PHP. The CLI reserves `new` and `dev`, and `laravel -- <command>` reaches an application command with one of those names.
- **Agent mode** ([src/agent.rs](src/agent.rs)): when laravel/agent-detector's environment variables say a coding agent is running `laravel new`, the CLI asks no questions, logs progress to a file, and prints one JSON line with the result.
- **Install ping** ([src/new/mod.rs](src/new/mod.rs)): once `laravel new` has chosen a language and finished prompting, it sends a best-effort `GET` request to `https://laravel.com/new-install` (overridable via `LARAVEL_CLI_NEW_INSTALL_URL`) with `User-Agent: Laravel Installer`, `X-Language` (`php`, `rust`, or `go`), and `X-Agent` when a known coding agent is detected.
- **Update notice** ([src/update.rs](src/update.rs)): `laravel new` checks the same `releases/latest` redirect for laravel/cli-releases (cached in `~/.laravel/latest-version`) and offers to reinstall through laravel.com/install.sh. Laravel Herd's copy shows no notice, because Herd downloads new releases from laravel/cli-releases itself (the macOS archives' names are part of that contract).

The other modules are [src/main.rs](src/main.rs) (argument dispatch, help, and clap error rewording), [src/prompt.rs](src/prompt.rs) (cliclack prompts and cancellation), and [src/style.rs](src/style.rs) (output that matches Laravel Rust's console palette, since the CLI doesn't depend on the framework).

`laravel new` opens with an animated banner ([src/style/banner.rs](src/style/banner.rs)). It plays the frames in `src/style/banner.bin`, picking the drawing made for the terminal's cell shape, skips to the last frame on a keypress (Unix only), and swaps the running version into the "Laravel CLI" text. To change the artwork, run `python3 scripts/encode-banner.py <preview.sh>` on the designer's shell preview to rebuild `banner.bin`.

## Output style

Match the framework's console conventions. Messages are sentence-case status lines, errors have no `error:` prefix and put names in backticks, parser errors drop clap's tips, and colors follow `NO_COLOR`. Use the helpers in `style.rs` (`info`, `success`, `warn`, `error`, `task`) rather than printing directly.

## Developing

```shell
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt
```

`.github/workflows/tests.yml` runs `cargo test` on pull requests and on pushes to `main`.

`rust-toolchain.toml` pins the toolchain that release builds use. `rustfmt.toml` sets `max_width = 120`.

The tests in [tests/commands.rs](tests/commands.rs) run the real binary. Tests that create applications serve starter releases and tag archives from a local HTTP server and point `LARAVEL_CLI_REPOSITORIES` at it instead of `https://github.com`. They also put a fake `npm` on `PATH` and use a temporary `HOME`. Go and PHP tests need `go` and `php` installed.

If you run the tests or the CLI from inside a coding agent, unset the agent's environment variables first (such as `env -u AI_AGENT -u CLAUDECODE cargo test`). Otherwise the CLI switches to agent mode and the tests that expect prompts or normal output fail.

## Releasing

Releases are built with [dist](https://opensource.axo.dev/cargo-dist/) (configured in `dist-workspace.toml`) for seven targets: macOS, Linux (gnu and musl), and Windows, on x86_64 and aarch64. To release:

1. Bump `version` in `Cargo.toml`, run `cargo build` to update `Cargo.lock`, and commit both as `Release X.Y.Z`.
2. Push `main`, then tag `vX.Y.Z` and push the tag.

`.github/workflows/release.yml` builds the binaries and creates the GitHub release with the binaries, checksums, and shell and PowerShell installers. After `dist build`, the workflow styles both installers to match the CLI's spinner and status markers with [scripts/style-installers.py](scripts/style-installers.py), then adds [scripts/pre-install.sh](scripts/pre-install.sh) to the shell installer with [scripts/add-pre-install.sh](scripts/add-pre-install.sh). These hand-added steps are why `dist-workspace.toml` sets `allow-dirty` to keep dist from regenerating the workflow. Don't create the release by hand. Run `dist plan` to preview it.
