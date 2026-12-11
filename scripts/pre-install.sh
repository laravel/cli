
# Inserted by `scripts/add-pre-install.sh` into dist's generated `laravel-cli-installer.sh`, just
# before its last line, so it runs before anything is downloaded. dist's installers can't run custom
# logic any other way.
#
# Laravel Herd and the Composer-based installer also provide a `laravel` command, and terminals may
# run theirs instead of the Laravel CLI. Stop before installing and say what to do about it.
# shellcheck shell=dash

check_existing_laravel() {
    local _existing
    _existing="$(command -v laravel 2>/dev/null)" || return 0
    _existing="$(printf '%s\n' "$_existing" | sed 's#//*#/#g')"
    case "$_existing" in
        # Reinstalling or updating the Laravel CLI.
        */.laravel/bin/laravel) return 0 ;;
        # A Windows command: WSL adds the Windows `Path` after Linux's `PATH`, and the installer puts
        # the Laravel CLI ahead of both.
        /mnt/[a-z]/*) return 0 ;;
    esac

    local _version
    _version="$("$_existing" --version </dev/null 2>/dev/null)"
    local _problem
    local _fix
    case "$_existing" in
        # Herd ships its own copy and downloads new releases itself, so a second one would only shadow it
        # or go stale.
        */Herd/bin/laravel)
            case "$_version" in
                "Laravel CLI "*)
                    _problem="Laravel Herd already provides the Laravel CLI"
                    _fix="Laravel Herd keeps it up to date, so there is nothing to install."
                    ;;
                *)
                    _problem="Laravel Herd's \`laravel\` command is already installed"
                    _fix="Update Laravel Herd to its latest version, which includes the Laravel CLI."
                    ;;
            esac
            ;;
        *)
            # A copy of the Laravel CLI somewhere else, which this install comes ahead of.
            case "$_version" in
                "Laravel CLI "*) return 0 ;;
            esac
            case "$_existing" in
                *composer/vendor/bin/laravel)
                    _problem="The Composer-based Laravel installer is already installed"
                    _fix="Remove it with \`composer global remove laravel/installer\`, then run this installer again."
                    ;;
                *)
                    _problem="Another \`laravel\` command is already installed"
                    _fix="Remove it, then run this installer again."
                    ;;
            esac
            ;;
    esac

    # Shown even with --quiet: the install stops, so say why.
    {
        echo "$_problem at $_existing."
        echo ""
        echo "$_fix"
    } >&2
    exit 1
}

check_existing_laravel
