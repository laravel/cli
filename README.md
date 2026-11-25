# Laravel CLI

The `laravel` command creates Laravel for Rust and Laravel for Go applications and runs their console commands.

## Install the CLI

On macOS and Linux, run:

```bash
curl -fsSL https://laravel.com/install.sh | sh
```

On Windows, run this in PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://laravel.com/install.ps1 | iex"
```

The installer downloads the `laravel` binary for your operating system and processor, then installs it in `~/.laravel/bin` (`%USERPROFILE%\.laravel\bin` on Windows) and adds that directory to your `PATH`. Open a new terminal afterward so the `PATH` change takes effect. To update the CLI, run the installer again.

If you have Rust installed, you may install the CLI with Cargo instead:

```bash
cargo install laravel-cli
```

> [!NOTE]
> The installer URLs and the `laravel-cli` crate aren't published yet. Until they are, install from a checkout with `cargo install --path . --locked`.

### Using the CLI alongside Herd

[Laravel Herd](https://herd.laravel.com) and the Composer-installed Laravel installer also provide a `laravel` command. When several directories on your `PATH` hold a `laravel` command, your shell runs the one in the first directory. To see which one that is, run:

```bash
which -a laravel
```

On Windows, run `Get-Command laravel -All` in PowerShell instead.

If Herd's `laravel` is listed first, its directory comes before `~/.laravel/bin` on your `PATH`. This happens when you install Herd after the CLI. On macOS, Herd adds its directory in `~/.zshrc` with a line under `# Herd injected PHP binary.`. Move the line the CLI's installer added, `. "$HOME/.config/laravel-cli/env.sh"`, below Herd's line, then open a new terminal. On Windows, the installer puts `%USERPROFILE%\.laravel\bin` first in your user `Path`. If Herd's `%USERPROFILE%\.config\herd\bin` is above it, open **Environment Variables**, edit your user `Path`, and move `%USERPROFILE%\.laravel\bin` to the top. In Git Bash, also remove any `alias laravel="laravel.bat"` line from your `.bashrc`.

Herd keeps working as before. Its `php`, `composer`, and `herd` commands are unaffected, and you can still run Herd's `laravel` by its full path, such as `~/Library/Application\ Support/Herd/bin/laravel new` on macOS.

## Create an application

You need Git and Node.js, along with [Rust](https://rustup.rs) for a Laravel for Rust application or [Go](https://go.dev/dl) for a Laravel for Go application. To create an application, run `laravel new` with the name of its directory:

```bash
laravel new example-app
```

The CLI asks whether to use PHP, Rust, or Go. To skip the question, such as in a script, pass `--php`, `--rust`, or `--go`.

For PHP, the CLI asks the Laravel installer's questions about starter kits and authentication, and accepts its options, such as `--react`, `--livewire`, `--database`, `--phpunit`, and `--no-boost`. Passing any of those options picks PHP. PHP applications need PHP and Composer.

When a coding agent runs `laravel new`, the CLI asks no questions and prints one line of JSON with the result. If it fails, the JSON includes the error and the path to a log of the installation. When a newer CLI is released, `laravel new` says so and offers to update first.

For Rust and Go, the CLI downloads the starter application, creates its `.env` file with a new application key, initializes a Git repository, installs the npm dependencies, and compiles the application, so its first command starts right away.

Then start the development server:

```bash
cd example-app
laravel dev
```

> [!NOTE]
> During the alpha, `laravel new` clones the starter application and frameworks from their `0.x` branches on GitHub with your Git credentials. If a download fails, check that Git can read the repositories, such as with `gh auth setup-git`. The CLI keeps the framework checkouts in `~/.laravel/sources`, one directory for each set of commits, and the application's `Cargo.toml` or `go.mod` points at them. Don't delete a checkout that an application still uses.

## Run application commands

From your application's directory, or any directory inside it, run the application's console commands through `laravel`:

```bash
laravel route:list
laravel route:list --json
laravel help route:list
laravel inspire
```

In a PHP application, `laravel route:list` runs `php artisan route:list`. In a Rust or Go application, the CLI compiles the application before each command and shows compiler output only when the build fails. A build that takes longer than a second shows a spinner, which disappears once the command starts. Commands keep their input, output, and exit status.

`laravel dev` runs the application's `npm run dev` script, or `composer run dev` in a PHP application, which starts the server, the queue worker, and Vite. The CLI reserves `new` and `dev`. To run application commands with those names, put `--` first, as in `laravel -- dev`. Use `laravel --help` for the CLI's help and `laravel -- --help` for the application's command list.

## Releases

Releases are built with [dist](https://opensource.axo.dev/cargo-dist/). Pushing a version tag such as `v0.1.0` runs `.github/workflows/release.yml`, which builds the binaries for each platform and publishes them, their checksums, and the shell and PowerShell installers to a GitHub release. Run `dist plan` to preview a release.

| Platform | Target |
| --- | --- |
| macOS, Apple silicon | `aarch64-apple-darwin` |
| macOS, Intel | `x86_64-apple-darwin` |
| Linux, x64 | `x86_64-unknown-linux-gnu`, or `x86_64-unknown-linux-musl` without glibc |
| Linux, ARM64 | `aarch64-unknown-linux-gnu` |
| Windows, x64 | `x86_64-pc-windows-msvc` |
| Windows, ARM64 | `aarch64-pc-windows-msvc` |

`https://laravel.com/install.sh` and `install.ps1` should redirect to the latest release's `laravel-cli-installer.sh` and `laravel-cli-installer.ps1`.

## Development

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

The tests need Git, Cargo, and Go. They create applications from local Git repositories by setting `LARAVEL_CLI_REPOSITORIES`, which replaces `https://github.com` in the repository URLs.
