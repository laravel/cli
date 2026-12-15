use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};

use tempfile::TempDir;

fn laravel(directory: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_laravel"));
    command
        .current_dir(directory)
        .env_remove("LARAVEL_CLI_PACKAGE_MANAGER")
        .env_remove("LARAVEL_CLI_EXTENSION_CLOUD");
    command
}

/// Write an executable script to `path`.
#[cfg(unix)]
fn executable(path: &Path, contents: &str) {
    use std::os::unix::fs::PermissionsExt;
    write(path, contents);
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// `PATH` with only `bin` and the system's own programs, so nothing else installed here is found.
#[cfg(unix)]
fn isolated_path(bin: &Path) -> std::ffi::OsString {
    std::env::join_paths([bin, Path::new("/usr/bin"), Path::new("/bin")]).unwrap()
}

fn successful(output: Output) -> Output {
    assert!(output.status.success(), "{output:?}");
    output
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

/// A stand-in for github.com: a local HTTP server and the files it serves, which `site` holds.
struct GitHub {
    _root: TempDir,
    /// The directory without symbolic links, as the CLI reports it, such as macOS's `/private/var`.
    path: PathBuf,
    url: String,
}

impl GitHub {
    /// Serve `site/<path>` with 200 and `site/<path>.redirect` as a 302 to the URL inside it.
    fn new() -> Self {
        let root = TempDir::new().unwrap();
        let path = root.path().canonicalize().unwrap();
        let site = path.join("site");
        fs::create_dir(&site).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut request = String::new();
                BufReader::new(&stream).read_line(&mut request).unwrap();
                let path = site.join(request.split(' ').nth(1).unwrap().trim_start_matches('/'));
                let redirect = path.with_file_name(format!("{}.redirect", path.file_name().unwrap().display()));
                let (head, body) = if path.is_file() {
                    ("200 OK".to_owned(), fs::read(&path).unwrap())
                } else if let Ok(location) = fs::read_to_string(&redirect) {
                    (format!("302 Found\r\nLocation: {location}"), Vec::new())
                } else {
                    ("404 Not Found".to_owned(), Vec::new())
                };
                let head = format!(
                    "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&body));
            }
        });
        Self { _root: root, path, url }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    /// Publish `files` as `repository`'s latest release, tagged `tag`, the way GitHub archives tags.
    fn release(&self, repository: &str, tag: &str, files: &[(&str, &str)]) {
        let name = repository.rsplit('/').next().unwrap();
        let staging = self.path().join("staging");
        let directory = format!("{name}-{}", tag.trim_start_matches('v'));
        for (path, contents) in files {
            write(&staging.join(&directory).join(path), contents);
        }
        let repository = self.path().join("site").join(repository);
        let archive = repository.join(format!("archive/refs/tags/{tag}.tar.gz"));
        fs::create_dir_all(archive.parent().unwrap()).unwrap();
        successful(
            Command::new("tar")
                .arg("-czf")
                .arg(&archive)
                .arg("-C")
                .arg(&staging)
                .arg(&directory)
                .output()
                .unwrap(),
        );
        self.redirect_latest(&repository, &format!("releases/tag/{tag}"));
    }

    /// Redirect `releases/latest` under the site's `repository` directory to `location` beside it.
    fn redirect_latest(&self, repository: &Path, location: &str) {
        let relative = repository.strip_prefix(self.path().join("site")).unwrap();
        let url = format!("{}/{}/{location}", self.url, relative.display());
        write(&repository.join("releases/latest.redirect"), &url);
    }
}

/// GitHub with a release of the Rust starter app, which depends on a local `laravel-rust` by path.
fn github() -> GitHub {
    let github = GitHub::new();
    let framework = github.path().join("framework");
    write(
        &framework.join("Cargo.toml"),
        "[package]\nname = \"laravel-rust\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(&framework.join("src/lib.rs"), "");
    github.release(
        "laravel/rust",
        "v0.2.0",
        &[
            ("Cargo.toml", &rust_manifest(&framework)),
            ("src/lib.rs", ""),
            ("src/main.rs", RUST_MAIN),
            (".env.example", "APP_NAME=Example\nAPP_KEY=\nREVERB_APP_KEY=\n"),
        ],
    );
    github
}

fn rust_manifest(framework: &Path) -> String {
    format!(
        "[package]\nname = \"starter\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [lib]\nname = \"app\"\n\n\
         [dependencies]\nlaravel-rust = {{ path = {:?}, features = [] }}\n",
        framework.display().to_string()
    )
}

/// `laravel new` against `github`, with a fake `npm` and a temporary home directory.
fn new_command(github: &GitHub, parent: &Path) -> Command {
    let bin = github.path().join("bin");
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
        .env("LARAVEL_CLI_REPOSITORIES", &github.url)
        .env("LARAVEL_CLI_NEW_INSTALL_URL", "")
        .env("HOME", github.path().join("home"))
        .env("PATH", path);
    command
}

fn created_app(github: &GitHub) -> PathBuf {
    let parent = github.path().join("projects with spaces");
    fs::create_dir(&parent).unwrap();
    successful(
        new_command(github, &parent)
            .args(["my-app", "--rust"])
            .output()
            .unwrap(),
    );
    parent.join("my-app")
}

#[test]
fn creates_rust_applications_from_the_starter_apps_latest_release() {
    let github = github();
    let parent = github.path().join("projects with spaces");
    fs::create_dir(&parent).unwrap();
    let output = successful(
        new_command(&github, &parent)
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

    // Only the package name changes; the release's dependencies stay as they are...
    let framework = github.path().join("framework");
    assert_eq!(
        fs::read_to_string(app.join("Cargo.toml")).unwrap(),
        rust_manifest(&framework).replace("\"starter\"", "\"my-app\"")
    );
    assert!(app.join("src/main.rs").is_file());
    assert!(!github.path().join("home/.laravel/sources").exists());

    let env = fs::read_to_string(app.join(".env")).unwrap();
    let key = env.lines().nth(1).unwrap().strip_prefix("APP_KEY=base64:").unwrap();
    use base64::Engine;
    assert_eq!(base64::engine::general_purpose::STANDARD.decode(key).unwrap().len(), 32);
    assert_eq!(
        [env.lines().next(), env.lines().nth(2)],
        [Some("APP_NAME=Example"), Some("REVERB_APP_KEY=")]
    );
    assert!(
        !app.join(".git").exists(),
        "no Git repository, and no history from the starter app"
    );
}

#[test]
fn creates_go_applications_from_the_starter_apps_latest_release() {
    let github = GitHub::new();
    let framework = github.path().join("framework");
    write(&framework.join("go.mod"), "module go.laravel.com\n\ngo 1.22\n");
    write(&framework.join("laravel.go"), "package laravel\n");
    let manifest = format!(
        "module app\n\ngo 1.22\n\nrequire go.laravel.com v0.1.0\n\nreplace go.laravel.com => {}\n",
        framework.display()
    );
    github.release(
        "laravel/go",
        "v0.1.0",
        &[
            ("go.mod", &manifest),
            (
                "main.go",
                "package main\n\nimport _ \"go.laravel.com\"\n\nfunc main() {}\n",
            ),
            (".env.example", "APP_KEY=\n"),
        ],
    );

    // A fake `go` records `go get` and hands everything else to the real Go...
    let go = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|directory| directory.join("go"))
        .find(|go| go.is_file())
        .unwrap();
    let gets = github.path().join("go-get.log");
    write(
        &github.path().join("bin/go"),
        &format!("#!/bin/sh\nif [ \"$1\" = get ]; then echo \"$PWD $*\" >> {gets:?}; exit 0; fi\nexec {go:?} \"$@\"\n"),
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(github.path().join("bin/go"), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let output = successful(
        new_command(&github, github.path())
            .args(["my-app", "--go"])
            .output()
            .unwrap(),
    );
    let app = github.path().join("my-app");
    assert!(String::from_utf8_lossy(&output.stderr).contains("https://laravel.com/go/docs"));

    // The application gets the newest framework release compatible with the starter's...
    assert_eq!(
        fs::read_to_string(&gets).unwrap(),
        format!("{} get go.laravel.com@v0.1\n", app.display())
    );
    assert_eq!(fs::read_to_string(app.join("go.mod")).unwrap(), manifest);
    assert!(app.join("app").is_file(), "the application is compiled");
    assert!(!app.join(".git").exists(), "no Git repository");
    assert!(
        fs::read_to_string(app.join(".env"))
            .unwrap()
            .starts_with("APP_KEY=base64:")
    );
}

#[test]
fn new_explains_starter_apps_without_a_release() {
    let github = GitHub::new();
    let parent = github.path();
    let go = github.path().join("site/laravel/go");

    // GitHub sends `releases/latest` to the release list when only prereleases or drafts exist...
    github.redirect_latest(&go, "releases");
    let output = new_command(&github, parent).args(["my-app", "--go"]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).lines().last(),
        Some(format!("`{}/laravel/go` has no stable release yet", github.url).as_str())
    );
    assert!(!parent.join("my-app").exists());

    let output = new_command(&github, parent)
        .args(["my-app", "--rust"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).lines().last(),
        Some(format!("couldn't find `{}/laravel/rust` (HTTP 404)", github.url).as_str())
    );

    // A release whose archive is missing leaves no partial application behind...
    github.redirect_latest(&go, "releases/tag/v0.1.0");
    let output = new_command(&github, parent).args(["my-app", "--go"]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(&format!(
            "couldn't download `{}/laravel/go/archive/refs/tags/v0.1.0.tar.gz`",
            github.url
        )),
        "{stderr}"
    );
    assert!(!parent.join("my-app").exists());
}

#[test]
fn new_refuses_existing_directories_and_unsafe_names_and_needs_a_language_without_a_terminal() {
    let github = github();
    let parent = github.path();
    fs::create_dir(parent.join("existing")).unwrap();
    fs::write(parent.join("existing/keep"), "unchanged").unwrap();
    let output = new_command(&github, parent)
        .args(["existing", "--rust"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(fs::read_to_string(parent.join("existing/keep")).unwrap(), "unchanged");

    assert!(
        !new_command(&github, parent)
            .args(["../escape", "--rust"])
            .status()
            .unwrap()
            .success()
    );
    assert!(!parent.parent().unwrap().join("escape").exists());

    let output = new_command(&github, parent)
        .arg("my-app")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stderr, b"choose a language with `--php`, `--rust`, or `--go`\n");

    let output = new_command(&github, parent)
        .args(["my-app", "--rust", "--react"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        output.stderr,
        b"the `--react` option only applies to PHP applications\n"
    );
    assert!(!parent.join("my-app").exists());

    let output = new_command(&github, parent)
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

    let output = new_command(&github, parent)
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
    let github = github();
    let app = created_app(&github);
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
fn runs_rust_commands_when_cargo_reports_a_noncanonical_manifest_path() {
    let root = TempDir::new().unwrap();
    let framework = root.path().join("framework");
    write(
        &framework.join("Cargo.toml"),
        "[package]\nname = \"laravel-rust\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(&framework.join("src/lib.rs"), "");

    let app = root.path().join("app");
    let manifest = app.join("Cargo.toml");
    write(&manifest, &rust_manifest(&framework));
    write(&app.join("src/lib.rs"), "");
    write(&app.join("src/main.rs"), RUST_MAIN);

    #[cfg(unix)]
    {
        // Cargo retains the symlink on Unix; on Windows its ordinary path omits the verbatim prefix...
        let target = app.join("App.toml");
        fs::rename(&manifest, &target).unwrap();
        std::os::unix::fs::symlink(&target, &manifest).unwrap();
    }

    let output = successful(laravel(&app).arg("route:list").output().unwrap());
    assert_eq!(output.stdout, b"\"route:list\"\n");
}

#[test]
fn runs_go_commands_with_the_application_exit_status() {
    let root = TempDir::new().unwrap();
    let app = root.path().join("app");
    write(
        &app.join("go.mod"),
        "module app\n\ngo 1.22\n\nrequire go.laravel.com v0.1.0\n\nreplace go.laravel.com => ./framework\n",
    );
    write(&app.join("framework/go.mod"), "module go.laravel.com\n\ngo 1.22\n");
    write(&app.join("framework/laravel.go"), "package laravel\n");
    write(
        &app.join("main.go"),
        "package main\n\nimport (\n\t\"fmt\"\n\t\"os\"\n\n\t_ \"go.laravel.com\"\n)\n\nfunc main() {\n\tfor _, arg := range os.Args[1:] {\n\t\tfmt.Println(arg)\n\t}\n\tif len(os.Args) > 1 && os.Args[1] == \"fail\" {\n\t\tos.Exit(37)\n\t}\n}\n",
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

#[cfg(unix)]
#[test]
fn finds_go_installed_by_the_cli_before_it_is_on_path() {
    let root = TempDir::new().unwrap();
    let home = root.path().join("home");
    let go = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|directory| directory.join("go"))
        .find(|go| go.is_file())
        .unwrap();
    let path = std::env::join_paths(
        std::env::split_paths(&std::env::var_os("PATH").unwrap()).filter(|directory| !directory.join("go").is_file()),
    )
    .unwrap();

    // Without a terminal to ask in, a missing Go fails the way it always has...
    let output = laravel(root.path())
        .args(["new", "my-app", "--go"])
        .env("HOME", &home)
        .env("PATH", &path)
        .env("LARAVEL_CLI_NEW_INSTALL_URL", "")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).lines().last(),
        Some("`go` isn't installed; install Go from https://go.dev/dl")
    );
    assert!(!root.path().join("my-app").exists());

    // ...and Go in `~/.laravel/go` builds and runs commands before a new terminal puts it on `PATH`.
    fs::create_dir_all(home.join(".laravel")).unwrap();
    std::os::unix::fs::symlink(go.parent().unwrap().parent().unwrap(), home.join(".laravel/go")).unwrap();
    let app = root.path().join("app");
    write(
        &app.join("go.mod"),
        "module app\n\ngo 1.22\n\nrequire go.laravel.com v0.1.0\n\nreplace go.laravel.com => ./framework\n",
    );
    write(&app.join("framework/go.mod"), "module go.laravel.com\n\ngo 1.22\n");
    write(&app.join("framework/laravel.go"), "package laravel\n");
    write(
        &app.join("main.go"),
        "package main\n\nimport (\n\t\"fmt\"\n\t\"os\"\n\n\t_ \"go.laravel.com\"\n)\n\nfunc main() { fmt.Println(os.Args[1:]) }\n",
    );
    let output = successful(
        laravel(&app)
            .arg("route:list")
            .env("HOME", &home)
            .env("PATH", &path)
            .output()
            .unwrap(),
    );
    assert_eq!(output.stdout, b"[route:list]\n");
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
    let github = github();
    let app = created_app(&github);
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
    let github = github();
    let parent = github.path();
    let output = new_command(&github, parent)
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

    let output = new_command(&github, parent)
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

struct PingRequest {
    line: String,
    headers: HashMap<String, String>,
}

/// A local HTTP server that records each ping's request line and lowercased headers.
struct PingServer {
    url: String,
    requests: Arc<Mutex<Vec<PingRequest>>>,
}

impl PingServer {
    fn new(status: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/new-install", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&requests);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(&stream);
                let mut request_line = String::new();
                if reader.read_line(&mut request_line).unwrap() == 0 {
                    continue;
                }
                let mut headers = HashMap::new();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let trimmed = line.trim_end_matches(['\r', '\n']);
                    if trimmed.is_empty() {
                        break;
                    }
                    if let Some((name, value)) = trimmed.split_once(':') {
                        headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
                    }
                }
                recorded.lock().unwrap().push(PingRequest {
                    line: request_line.trim().to_owned(),
                    headers,
                });
                let response = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                let _ = stream.write_all(response.as_bytes());
            }
        });
        Self { url, requests }
    }

    fn take(&self) -> Vec<PingRequest> {
        std::mem::take(&mut *self.requests.lock().unwrap())
    }
}

#[test]
fn new_pings_with_language_and_agent_headers_and_ignores_ping_failures() {
    let github = github();
    let ping = PingServer::new("200 OK");
    let parent = github.path();

    // Rust without an agent: sends User-Agent and X-Language, omits X-Agent.
    successful(
        new_command(&github, parent)
            .args(["rust-app", "--rust"])
            .env("LARAVEL_CLI_NEW_INSTALL_URL", &ping.url)
            .output()
            .unwrap(),
    );
    let requests = ping.take();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].line, "GET /new-install HTTP/1.1");
    assert_eq!(
        requests[0].headers.get("user-agent").map(String::as_str),
        Some("Laravel Installer")
    );
    assert_eq!(requests[0].headers.get("x-language").map(String::as_str), Some("rust"));
    assert_eq!(requests[0].headers.get("x-agent"), None);

    // Go under Claude Code: maps Claude to "Claude Code" and sends x-language: go.
    let _ = new_command(&github, parent)
        .args(["go-app", "--go"])
        .env("LARAVEL_CLI_NEW_INSTALL_URL", &ping.url)
        .env("CLAUDECODE", "1")
        .output()
        .unwrap();
    let requests = ping.take();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].headers.get("user-agent").map(String::as_str),
        Some("Laravel Installer")
    );
    assert_eq!(requests[0].headers.get("x-language").map(String::as_str), Some("go"));
    assert_eq!(
        requests[0].headers.get("x-agent").map(String::as_str),
        Some("Claude Code")
    );

    // PHP under Cursor: fake php/composer so ask() succeeds and ping runs before composer create-project.
    let php_bin = github.path().join("php-bin");
    write(
        &php_bin.join("php"),
        "#!/bin/sh\nprintf 'ctype\\nfilter\\nhash\\nmbstring\\nopenssl\\nsession\\ntokenizer\\n'\n",
    );
    write(&php_bin.join("composer"), "#!/bin/sh\nexit 0\n");
    write(&php_bin.join("npm"), "#!/bin/sh\nexit 0\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for tool in ["php", "composer", "npm"] {
            fs::set_permissions(php_bin.join(tool), fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let php_path = std::env::join_paths(
        std::iter::once(php_bin).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())),
    )
    .unwrap();
    let _ = new_command(&github, parent)
        .args(["php-app", "--php"])
        .env("PATH", php_path)
        .env("LARAVEL_CLI_NEW_INSTALL_URL", &ping.url)
        .env("CURSOR_AGENT", "1")
        .output()
        .unwrap();
    let requests = ping.take();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].headers.get("user-agent").map(String::as_str),
        Some("Laravel Installer")
    );
    assert_eq!(requests[0].headers.get("x-language").map(String::as_str), Some("php"));
    assert_eq!(requests[0].headers.get("x-agent").map(String::as_str), Some("Cursor"));

    // Unknown AI_AGENT enables agent mode without sending X-Agent.
    successful(
        new_command(&github, parent)
            .args(["agent-app", "--rust"])
            .env("LARAVEL_CLI_NEW_INSTALL_URL", &ping.url)
            .env("AI_AGENT", "test-agent")
            .output()
            .unwrap(),
    );
    let requests = ping.take();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].headers.get("x-language").map(String::as_str), Some("rust"));
    assert_eq!(requests[0].headers.get("x-agent"), None);

    // Failures before creation don't send a ping.
    let existing = new_command(&github, parent)
        .args(["rust-app", "--rust"])
        .env("LARAVEL_CLI_NEW_INSTALL_URL", &ping.url)
        .output()
        .unwrap();
    assert!(!existing.status.success());
    let no_language = new_command(&github, parent)
        .arg("other-app")
        .env("LARAVEL_CLI_NEW_INSTALL_URL", &ping.url)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!no_language.status.success());
    assert!(ping.take().is_empty());

    // A failing or unreachable ping endpoint never breaks `laravel new`.
    let failing = PingServer::new("500 Internal Server Error");
    successful(
        new_command(&github, parent)
            .args(["rust-500", "--rust"])
            .env("LARAVEL_CLI_NEW_INSTALL_URL", &failing.url)
            .output()
            .unwrap(),
    );
    assert_eq!(failing.take().len(), 1);

    let closed_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let closed_url = format!("http://{}/new-install", closed_listener.local_addr().unwrap());
    drop(closed_listener);
    successful(
        new_command(&github, parent)
            .args(["rust-offline", "--rust"])
            .env("LARAVEL_CLI_NEW_INSTALL_URL", &closed_url)
            .output()
            .unwrap(),
    );
}

/// A stand-in for npm that installs a `cloud` program into the directory it runs in, recording the
/// arguments it was given.
const NPM: &str = "#!/bin/sh\n\
    echo \"$*\" >> \"$NPM_LOG\"\n\
    mkdir -p node_modules/.bin\n\
    printf '#!/bin/sh\\necho \"installed cloud $*\"\\n' > node_modules/.bin/cloud\n\
    chmod +x node_modules/.bin/cloud\n";

#[cfg(unix)]
#[test]
fn installs_an_npm_extension_with_npm_and_prefers_the_applications_copy() {
    use std::os::unix::fs::PermissionsExt;

    let github = GitHub::new();
    let bin = github.path().join("bin");
    write(&bin.join("npm"), NPM);
    fs::set_permissions(bin.join("npm"), fs::Permissions::from_mode(0o755)).unwrap();
    write(
        &github.path().join("site/npm/@laravel/cloud-cli/latest"),
        "{\"name\":\"@laravel/cloud-cli\",\"version\":\"2.0.0\"}",
    );
    let app = github.path().join("app");
    write(
        &app.join("go.mod"),
        "module app\n\ngo 1.27\n\nrequire go.laravel.com v0.3.0\n",
    );
    let home = github.path().join("home");
    let log = github.path().join("npm.log");
    let path = std::env::join_paths([bin.as_path(), Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
    let output = |args: &[&str]| {
        laravel(&app)
            .args(args)
            .env("HOME", &home)
            .env("PATH", &path)
            .env("NPM_LOG", &log)
            .env("LARAVEL_CLI_NPM_REGISTRY", format!("{}/npm", github.url))
            .env_remove("LARAVEL_CLI_EXTENSION_CLOUD")
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };

    let missing = output(&["cloud", "deploy"]);
    assert_eq!(
        String::from_utf8_lossy(&missing.stderr),
        "Laravel Cloud isn't installed; run `laravel extension install cloud`, or `laravel -- cloud` for the \
         application's own `cloud` command\n"
    );
    let undeployable = output(&["deploy"]);
    assert_eq!(undeployable.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&undeployable.stderr),
        "Laravel Cloud isn't installed; run `laravel extension install cloud` to deploy this application, or \
         `laravel -- deploy` for the application's own `deploy` command\n"
    );
    assert_eq!(
        String::from_utf8_lossy(&output(&["ship"]).stderr),
        "Laravel Cloud isn't installed; run `laravel extension install cloud` to ship this application, or \
         `laravel -- ship` for the application's own `ship` command\n"
    );

    // The package's latest version on the registry is the one npm installs...
    successful(output(&["extension", "install", "cloud"]));
    let installed = home.join(".laravel/extensions/cloud");
    let npm = fs::read_to_string(&log).unwrap();
    assert!(npm.starts_with("install --omit=dev "), "{npm}");
    assert!(npm.contains(" @laravel/cloud-cli@2.0.0 "), "{npm}");
    assert!(npm.contains(&format!("--registry={}/npm", github.url)), "{npm}");
    let record = fs::read_to_string(installed.join("installed.toml")).unwrap();
    assert!(record.contains("version = \"2.0.0\""), "{record}");
    assert!(record.contains("package = \"@laravel/cloud-cli\""), "{record}");
    assert_eq!(
        String::from_utf8(successful(output(&["cloud", "deploy", "--json"])).stdout).unwrap(),
        "installed cloud deploy --json\n"
    );
    assert_eq!(
        String::from_utf8(successful(output(&["deploy", "production"])).stdout).unwrap(),
        "installed cloud deploy production\n"
    );
    assert_eq!(
        String::from_utf8(successful(output(&["ship", "--region=us-east-2"])).stdout).unwrap(),
        "installed cloud ship --region=us-east-2\n"
    );
    let upgrade = output(&["extension", "upgrade", "cloud"]);
    assert!(
        String::from_utf8_lossy(&upgrade.stderr).contains("Laravel Cloud 2.0.0 is the latest version."),
        "{upgrade:?}"
    );

    // An application that depends on the package runs its own copy...
    write(
        &app.join("node_modules/@laravel/cloud-cli/package.json"),
        "{\"name\":\"@laravel/cloud-cli\",\"version\":\"3.0.0\",\"bin\":{\"cloud\":\"bin/run.js\"}}",
    );
    write(
        &app.join("node_modules/.bin/cloud"),
        "#!/bin/sh\necho \"application cloud $*\"\n",
    );
    fs::set_permissions(app.join("node_modules/.bin/cloud"), fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        String::from_utf8(successful(output(&["cloud", "deploy"])).stdout).unwrap(),
        "application cloud deploy\n"
    );
    assert_eq!(
        String::from_utf8(successful(output(&["deploy"])).stdout).unwrap(),
        "application cloud deploy\n"
    );
    let list = String::from_utf8(successful(output(&["extension", "list"])).stdout).unwrap();
    assert!(list.contains("cloud  3.0.0, the application's copy"), "{list}");

    successful(output(&["extension", "remove", "cloud"]));
    assert!(!installed.exists());

    // With no other copy, the program on `PATH` runs...
    fs::remove_dir_all(app.join("node_modules")).unwrap();
    write(&bin.join("cloud"), "#!/bin/sh\necho \"path cloud $*\"\n");
    fs::set_permissions(bin.join("cloud"), fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        String::from_utf8(successful(output(&["deploy"])).stdout).unwrap(),
        "path cloud deploy\n"
    );

    // ...and the build `LARAVEL_CLI_EXTENSION_CLOUD` names wins over every other copy...
    let local = github.path().join("cloud-cli/bin/run.js");
    write(
        &local,
        "#!/bin/sh\necho \"local cloud $*\" \"$LARAVEL_PROJECT_LANGUAGE\"\n",
    );
    fs::set_permissions(&local, fs::Permissions::from_mode(0o755)).unwrap();
    let with_local = |build: &Path| {
        laravel(&app)
            .arg("deploy")
            .env("HOME", &home)
            .env("PATH", &path)
            .env("LARAVEL_CLI_EXTENSION_CLOUD", build)
            .output()
            .unwrap()
    };
    assert_eq!(
        String::from_utf8(successful(with_local(&local)).stdout).unwrap(),
        "local cloud deploy go\n"
    );
    let gone = github.path().join("gone.js");
    assert_eq!(
        String::from_utf8_lossy(&with_local(&gone).stderr),
        format!(
            "`LARAVEL_CLI_EXTENSION_CLOUD` names `{}`, which doesn't exist\n",
            gone.display()
        )
    );
}

/// A stand-in for npm that installs a `cloud` program printing the version it was installed at, or
/// fails when `NPM_FAIL` is set.
const VERSIONED_NPM: &str = r#"#!/bin/sh
if [ -n "$NPM_FAIL" ]; then
    echo "the registry is unavailable" >&2
    exit 1
fi
for arg; do
    case "$arg" in
        @laravel/cloud-cli@*) version="${arg#@laravel/cloud-cli@}" ;;
    esac
done
mkdir -p node_modules/.bin
printf '#!/bin/sh\necho "cloud %s $*"\n' "$version" > node_modules/.bin/cloud
chmod +x node_modules/.bin/cloud
"#;

#[cfg(unix)]
#[test]
fn pins_upgrades_repairs_and_keeps_installed_extensions_when_installs_fail() {
    let github = GitHub::new();
    let bin = github.path().join("bin");
    executable(&bin.join("npm"), VERSIONED_NPM);
    let latest = |version: &str| {
        write(
            &github.path().join("site/npm/@laravel/cloud-cli/latest"),
            &format!("{{\"name\":\"@laravel/cloud-cli\",\"version\":\"{version}\"}}"),
        );
    };
    let home = github.path().join("home");
    let extensions = home.join(".laravel/extensions");
    let installed = extensions.join("cloud");
    let path = isolated_path(&bin);
    let run = |args: &[&str], fail: bool| {
        let mut command = laravel(github.path());
        command
            .args(args)
            .env("HOME", &home)
            .env("PATH", &path)
            .env("LARAVEL_CLI_NPM_REGISTRY", format!("{}/npm", github.url))
            .stdin(Stdio::null());
        if fail {
            command.env("NPM_FAIL", "1");
        }
        command.output().unwrap()
    };
    let deploy = || String::from_utf8(successful(run(&["deploy"], false)).stdout).unwrap();
    let stderr = |output: Output| String::from_utf8_lossy(&output.stderr).into_owned();

    // A pinned version stays when upgrading, until a plain install unpins it...
    latest("2.0.0");
    successful(run(&["extension", "install", "cloud", "--pin=1.0.0"], false));
    assert_eq!(deploy(), "cloud 1.0.0 deploy\n");
    assert!(
        fs::read_to_string(installed.join("installed.toml"))
            .unwrap()
            .contains("pinned = true")
    );
    assert!(
        stderr(successful(run(&["extension", "upgrade"], false)))
            .contains("Laravel Cloud is pinned to 1.0.0; run `laravel extension install cloud` to upgrade it."),
    );
    successful(run(&["extension", "install", "cloud"], false));
    assert_eq!(deploy(), "cloud 2.0.0 deploy\n");
    assert!(
        fs::read_to_string(installed.join("installed.toml"))
            .unwrap()
            .contains("pinned = false")
    );

    // A copy missing its program installs again, rather than counting as installed...
    fs::remove_dir_all(installed.join("node_modules")).unwrap();
    assert!(stderr(run(&["deploy"], false)).starts_with("Laravel Cloud isn't installed"));
    let reinstall = stderr(successful(run(&["extension", "install", "cloud"], false)));
    assert!(reinstall.contains("Laravel Cloud 2.0.0 installed"), "{reinstall}");
    assert_eq!(deploy(), "cloud 2.0.0 deploy\n");

    // A failed upgrade keeps the installed copy, and leaves nothing behind...
    latest("3.0.0");
    let failed = run(&["extension", "upgrade", "cloud"], true);
    assert_eq!(failed.status.code(), Some(1));
    assert!(stderr(failed).contains("npm couldn't install `@laravel/cloud-cli@3.0.0`"));
    assert_eq!(deploy(), "cloud 2.0.0 deploy\n");
    let leftovers = || {
        fs::read_dir(&extensions)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with('.'))
            .collect::<Vec<_>>()
    };
    assert_eq!(leftovers(), Vec::<String>::new());

    // An install interrupted after moving the old copy aside gets it back on the next install...
    let interrupted = extensions.join(".cloud-1");
    fs::create_dir(&interrupted).unwrap();
    fs::rename(&installed, interrupted.join("previous")).unwrap();
    assert_eq!(run(&["extension", "install", "cloud"], true).status.code(), Some(1));
    assert_eq!(deploy(), "cloud 2.0.0 deploy\n");
    assert_eq!(leftovers(), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn reserved_names_say_how_to_reach_the_applications_own_commands() {
    let root = TempDir::new().unwrap();
    let bin = root.path().join("bin");
    executable(&bin.join("php"), "#!/bin/sh\necho \"php $*\"\n");
    let app = root.path().join("app");
    write(
        &app.join("composer.json"),
        r#"{"require": {"php": "^8.2", "laravel/framework": "^12.0"}}"#,
    );
    write(&app.join("artisan"), "<?php\n");
    let path = isolated_path(&bin);
    let run = |args: &[&str]| {
        laravel(&app)
            .args(args)
            .env("HOME", root.path().join("home"))
            .env("PATH", &path)
            .output()
            .unwrap()
    };

    assert_eq!(
        String::from_utf8(successful(run(&["--", "deploy", "--force"])).stdout).unwrap(),
        "php artisan deploy --force\n"
    );
    let deploy = run(&["deploy"]);
    assert_eq!(deploy.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&deploy.stderr),
        "Laravel Cloud isn't installed; run `laravel extension install cloud` to deploy this application, or \
         `laravel -- deploy` for the application's own `deploy` command\n"
    );
    assert_eq!(
        String::from_utf8_lossy(&run(&["help", "deploy"]).stderr),
        "Laravel Cloud isn't installed; run `laravel extension install cloud`, or `laravel -- help deploy` for the \
         application's own `deploy` command\n"
    );

    let help = String::from_utf8(successful(run(&["help", "extension"])).stdout).unwrap();
    assert!(help.contains("Install an extension"), "{help}");
    let unknown = run(&["extension", "bogus"]);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&unknown.stderr).starts_with("unrecognized command `bogus`"),
        "{unknown:?}"
    );
}

#[cfg(unix)]
#[test]
fn dev_runs_the_dev_script_with_the_applications_package_manager() {
    let root = TempDir::new().unwrap();
    let bin = root.path().join("bin");
    for manager in ["npm", "pnpm"] {
        executable(&bin.join(manager), &format!("#!/bin/sh\necho \"{manager} $*\"\n"));
    }
    let app = root.path().join("app");
    write(
        &app.join("go.mod"),
        "module app\n\ngo 1.27\n\nrequire go.laravel.com v0.3.0\n",
    );
    write(&app.join("package-lock.json"), "{}");
    write(&app.join("pnpm-lock.yaml"), "");
    let path = isolated_path(&bin);
    let dev = || {
        let output = laravel(&app)
            .arg("dev")
            .env("HOME", root.path().join("home"))
            .env("PATH", &path)
            .output()
            .unwrap();
        String::from_utf8(successful(output).stdout).unwrap()
    };

    // With several lockfiles, npm's wins...
    assert_eq!(dev(), "npm run dev\n");
    fs::remove_file(app.join("package-lock.json")).unwrap();
    assert_eq!(dev(), "pnpm run dev\n");
    // `packageManager` wins over the lockfile, and one that isn't installed falls back to the first that is...
    write(&app.join("package.json"), r#"{"packageManager": "yarn@4.5.0"}"#);
    assert_eq!(dev(), "npm run dev\n");
}

#[cfg(unix)]
#[test]
fn new_installs_dependencies_with_the_chosen_package_manager() {
    let github = github();
    let framework = github.path().join("framework");
    // The starter's scripts run one another with `npm run`, and its lockfile is npm's...
    let manifest = "{\n    \"scripts\": {\n        \"dev\": \"concurrently \\\"npm run dev:server\\\" \\\"npm run dev:vite\\\"\"\n    }\n}\n";
    github.release(
        "laravel/rust",
        "v0.2.1",
        &[
            ("Cargo.toml", &rust_manifest(&framework)),
            ("src/lib.rs", ""),
            ("src/main.rs", RUST_MAIN),
            (".env.example", "APP_KEY=\n"),
            ("package.json", manifest),
            ("package-lock.json", "{}\n"),
        ],
    );
    executable(&github.path().join("bin/pnpm"), "#!/bin/sh\necho \"$*\" > pnpm.log\n");
    let parent = github.path().join("projects");
    fs::create_dir(&parent).unwrap();

    let output = successful(
        new_command(&github, &parent)
            .args(["my-app", "--rust"])
            .env("LARAVEL_CLI_PACKAGE_MANAGER", "pnpm")
            .output()
            .unwrap(),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("pnpm dependencies installed"), "{stderr}");
    let app = parent.join("my-app");
    assert_eq!(fs::read_to_string(app.join("pnpm.log")).unwrap(), "install\n");
    assert_eq!(
        fs::read_to_string(app.join("package.json")).unwrap(),
        manifest.replace("npm run", "pnpm run")
    );
    assert!(!app.join("package-lock.json").exists());

    // A manager that isn't installed fails before anything is installed or downloaded...
    let missing = new_command(&github, &parent)
        .args(["other-app", "--rust"])
        .env("LARAVEL_CLI_PACKAGE_MANAGER", "yarn")
        .env("PATH", isolated_path(&github.path().join("bin")))
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&missing.stderr)
            .ends_with("`LARAVEL_CLI_PACKAGE_MANAGER` is `yarn`, which isn't installed\n"),
        "{missing:?}"
    );
    assert!(!parent.join("other-app").exists());
}
