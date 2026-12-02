
# Inserted by `scripts/add-pre-install.sh` into dist's generated `laravel-cli-installer.sh`, just
# before its last line, so it runs before anything is downloaded. dist's installers can't run custom
# logic any other way.
#
# Laravel Herd and the Composer-based installer also provide a `laravel` command, and terminals may
# run theirs instead of the Laravel CLI. Stop before installing and say how to remove it.
# shellcheck shell=dash

check_existing_laravel() {
    local _existing
    _existing="$(command -v laravel 2>/dev/null)" || return 0
    # Reinstalling or updating the Laravel CLI.
    case "$_existing" in
        */.laravel/bin/laravel) return 0 ;;
        # A Windows command: WSL adds the Windows `Path` after Linux's `PATH`, and the installer puts
        # the Laravel CLI ahead of both.
        /mnt/[a-z]/*) return 0 ;;
    esac
    case "$("$_existing" --version </dev/null 2>/dev/null)" in
        "Laravel CLI "*) return 0 ;;
    esac

    _existing="$(printf '%s\n' "$_existing" | sed 's#//*#/#g')"
    local _owner="Another \`laravel\` command"
    local _fix="Remove it"
    case "$_existing" in
        */Herd/bin/laravel)
            _owner="Laravel Herd's \`laravel\` command"
            _fix="Update Laravel Herd to its latest version"
            ;;
        *composer/vendor/bin/laravel)
            _owner="The Composer-based Laravel installer"
            _fix="Remove it with \`composer global remove laravel/installer\`"
            ;;
    esac

    # Shown even with --quiet: the install stops, so say why.
    {
        echo "$_owner is already installed at $_existing."
        echo ""
        echo "$_fix, then run this installer again."
    } >&2
    exit 1
}

check_existing_laravel
