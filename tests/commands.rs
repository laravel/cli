use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use tempfile::TempDir;

fn laravel(directory: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_laravel"));
    command.current_dir(directory);
    command
}

fn successful(output: Output) -> Output {
    assert!(output.status.success(), "{output:?}");
    output
}

fn git(directory: &Path, args: &[&str]) {
    successful(Command::new("git").current_dir(directory).args(args).output().unwrap());
}

fn write(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

/// An application binary that echoes its arguments, fails on `fail`, and echoes stdin on `stdin`.
const RUST_MAIN: &str = r#"
fn main() {
    let unused = 1;
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "fail") {
        eprintln!("application diagnostic");
        std::process::exit(37);
    }
    if args.first().is_some_and(|arg| arg == "stdin") {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
        print!("{line}");
    } else {
        for arg in args { println!("{arg:?}"); }
    }
}
"#;

/// Repositories laid out like github.com: the Rust starter app on `0.x`, and the framework
/// and package it depends on by sibling path.
fn repositories() -> TempDir {
    let root = TempDir::new().unwrap();
    for (repository, package, branch) in [
        ("laravel/rust-framework", "laravel-rust", "0.x"),
        ("laravel/rust-package", "laravel-rust-package", "main"),
        ("inertiajs/inertia-laravel-rust", "inertia-laravel-rust", "0.x"),
        ("laravel/vite-rust", "laravel-vite-rust", "0.x"),
    ] {
        let repository = root.path().join(repository);
        write(
            &repository.join("Cargo.toml"),
            &format!("[package]\nname = {package:?}\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
        );
        write(&repository.join("src/lib.rs"), "");
        commit(&repository, branch);
    }
    let app = root.path().join("laravel/rust");
    write(
        &app.join("Cargo.toml"),
        r#"
[package]
name = "starter"
version = "0.1.0"
edition = "2024"
[lib]
name = "app"
[dependencies]
laravel-rust = { path = "../rust-framework", features = [] }
laravel-rust-package = { path = "../rust-package" }
"#,
    );
    write(&app.join("src/lib.rs"), "");
    write(&app.join("src/main.rs"), RUST_MAIN);
    write(
        &app.join(".env.example"),
        "APP_NAME=Example\nAPP_KEY=\nREVERB_APP_KEY=\n",
    );
    commit(&app, "0.x");
    root
}

fn commit(repository: &Path, branch: &str) {
    git(repository, &["init", "--quiet", "--initial-branch", branch]);
    git(repository, &["add", "."]);
    git(
        repository,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--quiet",
            "-m",
            "Initial",
        ],
    );
}

/// `laravel new` with the fixture repositories, a fake `npm`, and a temporary home directory.
fn new_command(repositories: &Path, parent: &Path) -> Command {
    let bin = repositories.join("bin");
    write(&bin.join("npm"), "#!/bin/sh\nexit 0\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(bin.join("npm"), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = std::env::join_paths(
        std::iter::once(bin).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())),
    )
    .unwrap();
    let mut command = laravel(parent);
    command
        .arg("new")
        .env("LARAVEL_CLI_REPOSITORIES", repositories)
        .env("HOME", repositories.join("home"))
        .env("PATH", path);
    command
}

fn created_app(repositories: &TempDir) -> PathBuf {
    let parent = repositories.path().join("projects with spaces");
    fs::create_dir(&parent).unwrap();
    successful(
        new_command(repositories.path(), &parent)
            .args(["my-app", "--rust"])
            .output()
            .unwrap(),
    );
    parent.join("my-app")
}

#[test]
fn creates_rust_applications_from_the_starter_app_and_framework_checkouts() {
    let repositories = repositories();
    let parent = repositories.path().join("projects with spaces");
    fs::create_dir(&parent).unwrap();
    let output = successful(
        new_command(repositories.path(), &parent)
            .args(["my-app", "--rust"])
            .output()
            .unwrap(),
    );
    let app = parent.join("my-app");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<_> = stderr.lines().collect();
    assert_eq!(lines.len(), 15, "{stderr}");
    for (line, step) in lines.iter().zip([
        "Starter app downloaded  ",
        "npm dependencies installed  ",
        "Application compiled  ",
    ]) {
        assert!(line.starts_with(step) && line.ends_with('s'), "{stderr}");
    }
    assert_eq!(
        lines[3..].join("\n"),
        "Application ready\n\n\
         You can start your local development using:\n\n\
         1. cd my-app\n2. laravel migrate\n3. laravel dev\n\n\
         New to Laravel? Check out the documentation:\nhttps://laravel.com/rust/docs\n\n\
         Build something amazing!"
    );

    let manifest = fs::read_to_string(app.join("Cargo.toml"))
        .unwrap()
        .parse::<toml_edit::DocumentMut>()
        .unwrap();
    assert_eq!(manifest["package"]["name"].as_str(), Some("my-app"));
    assert_eq!(manifest["lib"]["name"].as_str(), Some("app"));
    let framework = PathBuf::from(manifest["dependencies"]["laravel-rust"]["path"].as_str().unwrap());
    let package = PathBuf::from(
        manifest["dependencies"]["laravel-rust-package"]["path"]
            .as_str()
            .unwrap(),
    );
    assert!(
        framework.starts_with(repositories.path().join("home/.laravel/sources")),
        "{framework:?}"
    );
    assert_eq!(framework.parent(), package.parent());
    assert!(framework.join("Cargo.toml").is_file() && package.join("Cargo.toml").is_file());

    let env = fs::read_to_string(app.join(".env")).unwrap();
    let key = env.lines().nth(1).unwrap().strip_prefix("APP_KEY=base64:").unwrap();
    use base64::Engine;
    assert_eq!(base64::engine::general_purpose::STANDARD.decode(key).unwrap().len(), 32);
    assert_eq!(
        [env.lines().next(), env.lines().nth(2)],
        [Some("APP_NAME=Example"), Some("REVERB_APP_KEY=")]
    );
    assert!(app.join(".git").is_dir());
    assert!(
        fs::read_dir(app.join(".git/refs/heads")).unwrap().next().is_none(),
        "the history isn't copied"
    );

    // A second application reuses the checkout of the same commits.
    successful(
        new_command(repositories.path(), &parent)
            .args(["second", "--rust"])
            .output()
            .unwrap(),
    );
    assert_eq!(
        fs::read_dir(repositories.path().join("home/.laravel/sources"))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn new_refuses_existing_directories_and_unsafe_names_and_needs_a_language_without_a_terminal() {
    let repositories = repositories();
    let parent = repositories.path();
    fs::create_dir(parent.join("existing")).unwrap();
    fs::write(parent.join("existing/keep"), "unchanged").unwrap();
    let output = new_command(parent, parent)
        .args(["existing", "--rust"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(fs::read_to_string(parent.join("existing/keep")).unwrap(), "unchanged");

    assert!(
        !new_command(parent, parent)
            .args(["../escape", "--rust"])
            .status()
            .unwrap()
            .success()
    );
    assert!(!parent.parent().unwrap().join("escape").exists());

    let output = new_command(parent, parent)
        .arg("my-app")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stderr, b"choose a language with `--php`, `--rust`, or `--go`\n");

    let output = new_command(parent, parent)
        .args(["my-app", "--rust", "--react"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        output.stderr,
        b"the `--react` option only applies to PHP applications\n"
    );
    assert!(!parent.join("my-app").exists());

    let output = new_command(parent, parent)
        .args(["my-app", "--rust", "--go"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        output
            .stderr
            .starts_with(b"argument `--rust` can't be used with `--go`\n"),
        "{output:?}"
    );
    assert!(!parent.join("my-app").exists());

    let output = new_command(parent, parent)
        .args(["my-app", "--database", "sqlite", "--database", "mysql"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        output
            .stderr
            .starts_with(b"argument `--database` can't be used multiple times\n"),
        "{output:?}"
    );
}

#[test]
fn runs_rust_commands_from_subdirectories_without_cargo_output() {
    let repositories = repositories();
    let app = created_app(&repositories);
    fs::create_dir(app.join("src/nested")).unwrap();
    let output = successful(
        laravel(&app.join("src/nested"))
            .args(["route:list", "--json", "a b", "", "--", "-q"])
            .output()
            .unwrap(),
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "\"route:list\"\n\"--json\"\n\"a b\"\n\"\"\n\"--\"\n\"-q\"\n"
    );
    assert!(output.stderr.is_empty(), "warnings stay hidden: {output:?}");

    let output = successful(laravel(&app).args(["--", "dev", "--help"]).output().unwrap());
    assert_eq!(output.stdout, b"\"dev\"\n\"--help\"\n");

    let output = laravel(&app).arg("fail").output().unwrap();
    assert_eq!(output.status.code(), Some(37));
    assert_eq!(output.stderr, b"application diagnostic\n");

    let mut child = laravel(&app)
        .arg("stdin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child.stdin.take().unwrap().write_all(b"interactive input\n").unwrap();
    assert_eq!(
        successful(child.wait_with_output().unwrap()).stdout,
        b"interactive input\n"
    );

    fs::write(
        app.join("src/main.rs"),
        "fn main() { let unused = 1; let _: u8 = \"broken\"; }",
    )
    .unwrap();
    let output = laravel(&app).arg("route:list").output().unwrap();
    assert_eq!(output.status.code(), Some(101));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("error[E0308]"), "{error}");
    assert!(!error.contains("warning"), "{error}");
    assert!(!error.contains("Compiling "), "{error}");
}

#[test]
fn runs_go_commands_with_the_application_exit_status() {
    let root = TempDir::new().unwrap();
    let app = root.path().join("app");
    write(
        &app.join("go.mod"),
        "module app\n\ngo 1.22\n\nrequire github.com/laravel/go-framework v0.1.0\n\nreplace github.com/laravel/go-framework => ./framework\n",
    );
    write(
        &app.join("framework/go.mod"),
        "module github.com/laravel/go-framework\n\ngo 1.22\n",
    );
    write(&app.join("framework/laravel.go"), "package laravel\n");
    write(
        &app.join("main.go"),
        "package main\n\nimport (\n\t\"fmt\"\n\t\"os\"\n\n\t_ \"github.com/laravel/go-framework\"\n)\n\nfunc main() {\n\tfor _, arg := range os.Args[1:] {\n\t\tfmt.Println(arg)\n\t}\n\tif len(os.Args) > 1 && os.Args[1] == \"fail\" {\n\t\tos.Exit(37)\n\t}\n}\n",
    );
    let output = successful(
        laravel(&app.join("framework"))
            .args(["route:list", "--json"])
            .output()
            .unwrap(),
    );
    assert_eq!(output.stdout, b"route:list\n--json\n");
    assert!(output.stderr.is_empty(), "{output:?}");

    let output = laravel(&app).arg("fail").output().unwrap();
    assert_eq!(output.status.code(), Some(37));
    assert!(
        output.stderr.is_empty(),
        "no `exit status` line from `go run`: {output:?}"
    );

    fs::write(app.join("main.go"), "package main\n\nfunc main() { broken }\n").unwrap();
    let output = laravel(&app).arg("route:list").output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("broken"), "{output:?}");
}

#[test]
fn runs_php_commands_through_artisan() {
    let root = TempDir::new().unwrap();
    let app = root.path().join("app");
    write(
        &app.join("composer.json"),
        r#"{"require": {"php": "^8.2", "laravel/framework": "^12.0"}}"#,
    );
    write(
        &app.join("artisan"),
        "<?php\nforeach (array_slice($argv, 1) as $arg) { echo $arg, \"\\n\"; }\nexit($argv[1] === 'fail' ? 37 : 0);\n",
    );
    fs::create_dir_all(app.join("app/Models")).unwrap();
    let output = successful(
        laravel(&app.join("app/Models"))
            .args(["route:list", "--json"])
            .output()
            .unwrap(),
    );
    assert_eq!(output.stdout, b"route:list\n--json\n");

    let output = laravel(&app).arg("fail").output().unwrap();
    assert_eq!(output.status.code(), Some(37));

    // An `artisan` file alone isn't a Laravel application...
    write(&app.join("composer.json"), r#"{"require": {"php": "^8.2"}}"#);
    let output = laravel(&app).arg("route:list").output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("no Laravel application found"));
}

#[cfg(unix)]
#[test]
fn forwards_non_unicode_arguments_without_loss() {
    use std::os::unix::ffi::OsStringExt;
    let repositories = repositories();
    let app = created_app(&repositories);
    let output = successful(
        laravel(&app)
            .arg(std::ffi::OsString::from_vec(vec![b'a', 0xff]))
            .output()
            .unwrap(),
    );
    assert_eq!(output.stdout, b"\"a\\xFF\"\n");
}

#[test]
fn cli_help_works_outside_an_application() {
    let root = TempDir::new().unwrap();
    let version = successful(laravel(root.path()).arg("--version").output().unwrap());
    assert_eq!(
        String::from_utf8_lossy(&version.stdout),
        format!("Laravel CLI {}\n", env!("CARGO_PKG_VERSION"))
    );
    assert!(
        String::from_utf8(successful(laravel(root.path()).arg("--help").output().unwrap()).stdout)
            .unwrap()
            .contains("laravel route:list --json")
    );
    let output = laravel(root.path()).arg("route:list").output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "no Laravel application found; run this command inside a Laravel application\n"
    );

    let output = laravel(root.path()).args(["new", "--rust"]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "missing required argument `<NAME>`\n"
    );
}

#[test]
fn agents_get_one_line_of_json_instead_of_progress() {
    let repositories = repositories();
    let parent = repositories.path();
    let output = new_command(parent, parent)
        .args(["my-app", "--rust"])
        .env("AI_AGENT", "test-agent")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["success"], true);
    assert_eq!(result["name"], "my-app");
    assert_eq!(result["directory"], parent.join("my-app").display().to_string());

    let output = new_command(parent, parent)
        .args(["my-app", "--rust"])
        .env("AI_AGENT", "test-agent")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["success"], false);
    assert!(result["error"].as_str().unwrap().contains("already exists"), "{result}");
    assert!(std::path::Path::new(result["log"].as_str().unwrap()).is_file());
}
