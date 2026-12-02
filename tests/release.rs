//! The release workflow runs `scripts/add-pre-install.sh`, which inserts `scripts/pre-install.sh`
//! into dist's shell installer so it stops when another `laravel` command is installed. dist owns
//! the workflow, so regenerating it drops that step without any error.

#[test]
fn release_workflow_adds_the_pre_install_check_to_the_shell_installer() {
    let workflow =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/.github/workflows/release.yml")).unwrap();

    assert!(
        workflow.contains("scripts/add-pre-install.sh target/distrib/laravel-cli-installer.sh"),
        "release.yml no longer adds scripts/pre-install.sh to the shell installer; put back the \
         \"Add the pre-install check to the shell installer\" step after `cp dist-manifest.json \"$BUILD_MANIFEST_NAME\"` \
         in the build-global-artifacts job"
    );
}

#[cfg(unix)]
mod pre_install {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::process::{Command, Output};

    /// The end of dist's installer: everything before the line that runs the install, then that line.
    const INSTALLER: &str = "#!/bin/sh\nset -u\n\
        download_binary_and_run_installer() {\n    echo installed\n}\n\n\
        download_binary_and_run_installer \"$@\" || exit 1\n";

    /// Runs the installer, with scripts/pre-install.sh added, with `PATH` holding only `laravel`
    /// at `path` (when given, printing `version`) and the system's tools.
    fn install(laravel: Option<(&str, &str)>) -> Output {
        install_from(INSTALLER, laravel)
    }

    /// [`install`], with `source` as dist's installer.
    fn install_from(source: &str, laravel: Option<(&str, &str)>) -> Output {
        let dir = tempfile::tempdir().unwrap();
        let installer = dir.path().join("installer.sh");
        std::fs::write(&installer, source).unwrap();
        let added = Command::new(concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/add-pre-install.sh"))
            .arg(&installer)
            .status()
            .unwrap();
        assert!(added.success());

        let mut path = String::from("/usr/bin:/bin");
        if let Some((relative, version)) = laravel {
            let laravel = dir.path().join(relative);
            std::fs::create_dir_all(laravel.parent().unwrap()).unwrap();
            std::fs::write(&laravel, format!("#!/bin/sh\necho '{version}'\n")).unwrap();
            std::fs::set_permissions(&laravel, std::fs::Permissions::from_mode(0o755)).unwrap();
            path = format!("{}:{path}", laravel.parent().unwrap().display());
        }

        Command::new("sh")
            .arg(&installer)
            .arg("--quiet")
            .env("PATH", path)
            .output()
            .unwrap()
    }

    fn assert_installed(output: &Output) {
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(String::from_utf8_lossy(&output.stdout), "installed\n");
    }

    fn assert_stopped(output: &Output, problem: &str, at: &str, fix: &str) {
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(String::from_utf8_lossy(&output.stdout), "");
        let stderr = String::from_utf8_lossy(&output.stderr);
        let (first, rest) = stderr.split_once('\n').unwrap();
        assert!(first.starts_with(&format!("{problem} at /")), "{stderr}");
        assert!(first.ends_with(&format!("{at}.")), "{stderr}");
        assert_eq!(rest, format!("\n{fix}\n"));
    }

    #[test]
    fn installs_without_another_laravel_command() {
        assert_installed(&install(None));
    }

    #[test]
    fn installs_over_the_laravel_cli() {
        assert_installed(&install(Some(("bin/laravel", "Laravel CLI 0.3.0"))));
        assert_installed(&install(Some((".laravel/bin/laravel", "broken"))));
    }

    #[test]
    fn installs_in_wsl_when_windows_has_another_laravel_command() {
        // WSL adds the Windows `Path` to `PATH`. `/mnt/c` can't be created here, so this stands in for `command -v`.
        let installer = INSTALLER.replacen(
            "set -u\n",
            "set -u\ncommand() {\n    echo /mnt/c/Users/me/AppData/Roaming/Composer/vendor/bin/laravel\n}\n",
            1,
        );

        assert_installed(&install_from(&installer, None));
    }

    #[test]
    fn stops_for_laravel_herd() {
        assert_stopped(
            &install(Some((
                "Library/Application Support/Herd/bin/laravel",
                "Laravel Installer 5.33.0",
            ))),
            "Laravel Herd's `laravel` command is already installed",
            "/Library/Application Support/Herd/bin/laravel",
            "Update Laravel Herd to its latest version, which includes the Laravel CLI.",
        );
    }

    #[test]
    fn stops_when_laravel_herd_provides_the_laravel_cli() {
        assert_stopped(
            &install(Some((
                "Library/Application Support/Herd/bin/laravel",
                "Laravel CLI 0.3.0",
            ))),
            "Laravel Herd already provides the Laravel CLI",
            "/Library/Application Support/Herd/bin/laravel",
            "Laravel Herd keeps it up to date, so there is nothing to install.",
        );
    }

    #[test]
    fn stops_for_the_composer_based_installer() {
        assert_stopped(
            &install(Some((".composer/vendor/bin/laravel", "Laravel Installer 5.33.0"))),
            "The Composer-based Laravel installer is already installed",
            "/.composer/vendor/bin/laravel",
            "Remove it with `composer global remove laravel/installer`, then run this installer again.",
        );
    }

    #[test]
    fn stops_for_another_laravel_command() {
        assert_stopped(
            &install(Some(("bin/laravel", "something else"))),
            "Another `laravel` command is already installed",
            "/bin/laravel",
            "Remove it, then run this installer again.",
        );
    }

    #[test]
    fn add_pre_install_refuses_an_installer_with_another_last_line() {
        let dir = tempfile::tempdir().unwrap();
        let installer = dir.path().join("installer.sh");
        std::fs::write(&installer, "#!/bin/sh\nmain \"$@\"\n").unwrap();

        let output = Command::new(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/add-pre-install.sh"))
            .arg(&installer)
            .output()
            .unwrap();

        assert_eq!(output.status.code(), Some(1));
        assert_eq!(std::fs::read_to_string(&installer).unwrap(), "#!/bin/sh\nmain \"$@\"\n");
    }
}
