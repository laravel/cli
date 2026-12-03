#!/usr/bin/env python3
"""Style cargo-dist's generated shell and PowerShell installers to match Laravel CLI's minimal output."""

from pathlib import Path
import sys


SH_HELPERS = r'''
_LARAVEL_SPINNER_PID=""

_laravel_styled() {
    [ "0" = "$PRINT_QUIET" ] && [ -t 2 ] && [ "${TERM:-}" != "dumb" ]
}

_laravel_color() {
    _laravel_styled && [ -z "${NO_COLOR:-}" ]
}

_laravel_sgr() {
    local _code="$1"
    local _text="$2"
    if _laravel_color && [ -n "$_text" ]; then
        printf '\033[%sm%s\033[0m' "$_code" "$_text"
    else
        printf '%s' "$_text"
    fi
}

_laravel_short_path() {
    local _path="$1"
    if [ -n "${HOME:-}" ]; then
        case "$_path" in
            "$HOME") printf '~'; return ;;
            "$HOME"/*) printf '~/%s' "${_path#"$HOME"/}"; return ;;
        esac
    fi
    printf '%s' "$_path"
}

_laravel_code_spans() {
    local _tone="$1"
    local _rest="$2"
    local _before=""
    local _code=""
    while :; do
        case "$_rest" in
            *\`*\`*)
                _before="${_rest%%\`*}"
                _rest="${_rest#*\`}"
                _code="${_rest%%\`*}"
                _rest="${_rest#*\`}"
                _laravel_sgr "$_tone" "$_before"
                if [ -n "$_tone" ]; then
                    printf '`%s`' "$_code"
                else
                    _laravel_sgr "36" "\`${_code}\`"
                fi
                ;;
            *)
                if [ -n "$_tone" ]; then
                    _laravel_sgr "$_tone" "$_rest"
                else
                    printf '%s' "$_rest"
                fi
                break
                ;;
        esac
    done
}

_laravel_spinner_start() {
    local _msg="$1"
    if ! _laravel_styled; then
        return
    fi
    _laravel_spinner_stop
    printf '\033[?25l' >&2
    trap '_laravel_spinner_stop' EXIT
    trap '_laravel_spinner_stop; exit 130' INT
    trap '_laravel_spinner_stop; exit 143' TERM
    (
        trap 'exit 0' TERM INT
        while :; do
            for _frame in '⠂' '⠒' '⠐' '⠰' '⠠' '⠤' '⠄' '⠆'; do
                printf '\r\033[K%s  %s' "$(_laravel_sgr "36" "$_frame")" "$_msg" >&2
                sleep 0.08 2>/dev/null || sleep 1
            done
        done
    ) </dev/null >/dev/null &
    _LARAVEL_SPINNER_PID=$!
}

_laravel_spinner_stop() {
    if [ -n "${_LARAVEL_SPINNER_PID:-}" ]; then
        kill "$_LARAVEL_SPINNER_PID" 2>/dev/null || true
        wait "$_LARAVEL_SPINNER_PID" 2>/dev/null || true
        _LARAVEL_SPINNER_PID=""
        printf '\r\033[K\033[?25h' >&2
    fi
}

_laravel_success() {
    local _msg="$1"
    if [ "0" != "$PRINT_QUIET" ]; then
        return
    fi
    _laravel_spinner_stop
    if ! _laravel_styled; then
        printf '%s\n' "$_msg" >&2
        return
    fi
    printf '%s  %s\n' "$(_laravel_sgr "32" "✔")" "$(_laravel_code_spans "32" "$_msg")" >&2
}

_laravel_hint() {
    local _msg="$1"
    if [ "0" != "$PRINT_QUIET" ]; then
        return
    fi
    if ! _laravel_styled; then
        printf '%s\n' "$_msg" >&2
        return
    fi
    printf '   %s\n' "$(_laravel_code_spans "" "$_msg")" >&2
}

_laravel_warn() {
    local _msg="$1"
    if [ "0" != "$PRINT_QUIET" ]; then
        return
    fi
    _laravel_spinner_stop
    if ! _laravel_styled; then
        printf '%s\n' "$_msg" >&2
        return
    fi
    printf '%s  %s\n' "$(_laravel_sgr "33" "▲")" "$(_laravel_code_spans "33" "$_msg")" >&2
}

_laravel_error() {
    local _msg="$1"
    local _detail="${2:-}"
    if [ "0" != "$PRINT_QUIET" ]; then
        return
    fi
    _laravel_spinner_stop
    if ! _laravel_styled; then
        printf '%s\n' "$_msg" >&2
        if [ -n "$_detail" ]; then
            printf '%s\n' "$_detail" >&2
        fi
        return
    fi
    printf '%s  %s\n' "$(_laravel_sgr "31" "✘")" "$(_laravel_code_spans "31" "$_msg")" >&2
    if [ -n "$_detail" ]; then
        local _line
        printf '%s\n' "$_detail" | while IFS= read -r _line; do
            if [ -n "$_line" ]; then
                printf '   %s\n' "$_line" >&2
            fi
        done
    fi
}
'''


PS1_HELPERS = r'''
$script:LaravelInProgress = $false
$script:Esc = [string][char]27
$script:ChSpin = [string][char]0x2802
$script:ChCheck = [string][char]0x2714
$script:ChCross = [string][char]0x2718

function Test-LaravelStyled {
  return (-not [Console]::IsOutputRedirected) -and ($env:TERM -ne "dumb")
}

function Test-LaravelColor {
  return (Test-LaravelStyled) -and ([string]::IsNullOrEmpty($env:NO_COLOR))
}

function Format-LaravelSgr([string]$Code, [string]$Text) {
  if ((Test-LaravelColor) -and ($Text.Length -gt 0)) {
    return "$($script:Esc)[${Code}m$Text$($script:Esc)[0m"
  }
  return $Text
}

function Format-LaravelCodeSpans([string]$Tone, [string]$Text) {
  $parts = $Text -split '`'
  $unpaired = ($parts.Length % 2) -eq 0
  $out = ""
  for ($i = 0; $i -lt $parts.Length; $i++) {
    $inside = ($i % 2) -eq 1
    if ($inside -and -not ($unpaired -and ($i -eq $parts.Length - 1))) {
      $span = '`' + $parts[$i] + '`'
      if ($Tone) {
        $out += $span
      } else {
        $out += Format-LaravelSgr "36" $span
      }
    } elseif ($inside) {
      $part = '`' + $parts[$i]
      if ($Tone) { $out += Format-LaravelSgr $Tone $part } else { $out += $part }
    } else {
      if ($Tone) { $out += Format-LaravelSgr $Tone $parts[$i] } else { $out += $parts[$i] }
    }
  }
  return $out
}

function Get-LaravelShortPath([string]$Path) {
  $homeDir = $HOME
  if (-not [string]::IsNullOrEmpty($homeDir)) {
    $trimmedHome = $homeDir.TrimEnd('\', '/')
    if ($Path -eq $trimmedHome) { return "~" }
    if ($Path.StartsWith("$trimmedHome\") -or $Path.StartsWith("$trimmedHome/")) {
      return "~" + $Path.Substring($trimmedHome.Length)
    }
  }
  return $Path
}

function Clear-LaravelProgress {
  if ($script:LaravelInProgress) {
    [Console]::Write("`r$($script:Esc)[K")
    $script:LaravelInProgress = $false
  }
}

function Show-LaravelProgress([string]$Message) {
  if (-not (Test-LaravelStyled)) { return }
  [Console]::Write("$(Format-LaravelSgr "36" $script:ChSpin)  $Message")
  $script:LaravelInProgress = $true
}

function Show-LaravelSuccess([string]$Message) {
  Clear-LaravelProgress
  if (-not (Test-LaravelStyled)) {
    Write-Information $Message
    return
  }
  [Console]::WriteLine("$(Format-LaravelSgr "32" $script:ChCheck)  $(Format-LaravelCodeSpans "32" $Message)")
}

function Show-LaravelHint([string]$Message) {
  if (-not (Test-LaravelStyled)) {
    Write-Information $Message
    return
  }
  [Console]::WriteLine("   $(Format-LaravelCodeSpans "" $Message)")
}

function Show-LaravelError([string]$Message) {
  Clear-LaravelProgress
  if (-not (Test-LaravelStyled)) {
    Write-Information $Message
    return
  }
  $lines = $Message -split "`r?`n"
  [Console]::WriteLine("$(Format-LaravelSgr "31" $script:ChCross)  $(Format-LaravelCodeSpans "31" $lines[0])")
  for ($i = 1; $i -lt $lines.Length; $i++) {
    if ($lines[$i].Length -gt 0) {
      [Console]::WriteLine("   $($lines[$i])")
    }
  }
}
'''


def replace_exact(content: str, old: str, new: str, label: str) -> str:
    count = content.count(old)
    if count != 1:
        raise RuntimeError(f"expected 1 occurrence of {label}, found {count}")
    return content.replace(old, new, 1)


def style_shell(path: Path) -> None:
    content = path.read_text(encoding="utf-8")

    # 1. Start spinner before downloading and capture downloader stderr
    content = replace_exact(
        content,
        '''    local _dir
    local _download_result=0
    local _is_first_url=1
    say "downloading $APP_NAME $APP_VERSION ${_arch}" 1>&2''',
        '''    local _dir
    local _download_result=0
    local _download_err=""
    local _is_first_url=1
    _laravel_spinner_start "Installing Laravel CLI $APP_VERSION..."''',
        "sh download start",
    )

    content = replace_exact(
        content,
        '''        if ! downloader "$_url" "$_file"; then
            say "failed to download $_url" 1>&2
            continue
        fi''',
        '''        if ! _download_err=$(downloader "$_url" "$_file" 2>&1); then
            say_verbose "failed to download $_url" 1>&2
            say_verbose "$_download_err" 1>&2
            continue
        fi''',
        "sh download capture",
    )

    content = replace_exact(
        content,
        '''    if [ "$_download_result" = "0" ]; then
        say "this may be a standard network error, but it may also indicate" 1>&2
        say "that $APP_NAME's release process is not working. When in doubt" 1>&2
        say "please feel free to open an issue!" 1>&2
        exit 1
    fi''',
        '''    if [ "$_download_result" = "0" ]; then
        _laravel_error "couldn't download Laravel CLI $APP_VERSION for $_arch" "$_download_err"
        exit 1
    fi''',
        "sh download failure",
    )

    # 2. Quiet raw "installing to" / per-file echo lines
    content = replace_exact(
        content,
        '    say "installing to $_install_dir"',
        '    say_verbose "installing to $_install_dir"',
        "sh installing to",
    )
    content = replace_exact(
        content,
        '        say "  $_bin_name"',
        '        say_verbose "  $_bin_name"',
        "sh bin name",
    )
    content = replace_exact(
        content,
        '        say "  $_lib_name"',
        '        say_verbose "  $_lib_name"',
        "sh lib name",
    )

    # 3. Replace "everything's installed!" and PATH/shadowed tail with single checkmark + optional PATH hint
    content = replace_exact(
        content,
        '''    say "everything's installed!"

    # Avoid modifying the users PATH if they are managing their PATH manually
    case :$PATH:
      in *:$_install_dir:*) NO_MODIFY_PATH=1 ;;
         *) ;;
    esac

    if [ "$_install_layout" = "flat" ]; then
        if [ "$NO_MODIFY_PATH" = "0" ] ||
            is_dist_env_script_sh "$_install_dir_expr" "$_legacy_env_script_path" ||
            is_dist_env_script_fish "$_install_dir_expr" "$_legacy_fish_env_script_path"
        then
            ensure mkdir -p "$RECEIPT_HOME"
            migrate_legacy_env_scripts \\
                "$_install_dir_expr" \\
                "$_legacy_env_script_path" \\
                "$_legacy_env_script_path_expr" \\
                "$_legacy_fish_env_script_path" \\
                "$_legacy_fish_env_script_path_expr" \\
                "$_env_script_path" \\
                "$_env_script_path_expr" \\
                "$_fish_env_script_path" \\
                "$_fish_env_script_path_expr"
        fi
    fi

    if [ "0" = "$NO_MODIFY_PATH" ]; then
        add_install_dir_to_ci_path "$_install_dir"
        add_install_dir_to_path "$_install_dir_expr" "$_env_script_path" "$_env_script_path_expr" ".profile" "sh"
        exit1=$?
        shotgun_install_dir_to_path "$_install_dir_expr" "$_env_script_path" "$_env_script_path_expr" ".profile .bashrc .bash_profile .bash_login" "sh"
        exit2=$?
        add_install_dir_to_path "$_install_dir_expr" "$_env_script_path" "$_env_script_path_expr" ".zshrc .zshenv" "sh"
        exit3=$?
        # This path may not exist by default
        ensure mkdir -p "$INFERRED_HOME/.config/fish/conf.d"
        exit4=$?
        add_install_dir_to_path "$_install_dir_expr" "$_fish_env_script_path" "$_fish_env_script_path_expr" ".config/fish/conf.d/$APP_NAME.env.fish" "fish"
        exit5=$?

        if [ "${exit1:-0}" = 1 ] || [ "${exit2:-0}" = 1 ] || [ "${exit3:-0}" = 1 ] || [ "${exit4:-0}" = 1 ] || [ "${exit5:-0}" = 1 ]; then
            say ""
            say "To add $_install_dir_expr to your PATH, either restart your shell or run:"
            say ""
            say "    source $_env_script_path_expr (sh, bash, zsh)"
            say "    source $_fish_env_script_path_expr (fish)"
        fi
    fi

    _shadowed_bins="$(check_for_shadowed_bins "$_install_dir" "$_bins")"
    if [ -n "$_shadowed_bins" ]; then
        warn "The following commands are shadowed by other commands in your PATH:$_shadowed_bins"
    fi''',
        '''    # Avoid modifying the users PATH if they are managing their PATH manually
    case :$PATH:
      in *:$_install_dir:*) NO_MODIFY_PATH=1 ;;
         *) ;;
    esac

    if [ "$_install_layout" = "flat" ]; then
        if [ "$NO_MODIFY_PATH" = "0" ] ||
            is_dist_env_script_sh "$_install_dir_expr" "$_legacy_env_script_path" ||
            is_dist_env_script_fish "$_install_dir_expr" "$_legacy_fish_env_script_path"
        then
            ensure mkdir -p "$RECEIPT_HOME"
            migrate_legacy_env_scripts \\
                "$_install_dir_expr" \\
                "$_legacy_env_script_path" \\
                "$_legacy_env_script_path_expr" \\
                "$_legacy_fish_env_script_path" \\
                "$_legacy_fish_env_script_path_expr" \\
                "$_env_script_path" \\
                "$_env_script_path_expr" \\
                "$_fish_env_script_path" \\
                "$_fish_env_script_path_expr"
        fi
    fi

    local _path_updated=0
    if [ "0" = "$NO_MODIFY_PATH" ]; then
        add_install_dir_to_ci_path "$_install_dir"
        add_install_dir_to_path "$_install_dir_expr" "$_env_script_path" "$_env_script_path_expr" ".profile" "sh"
        exit1=$?
        shotgun_install_dir_to_path "$_install_dir_expr" "$_env_script_path" "$_env_script_path_expr" ".profile .bashrc .bash_profile .bash_login" "sh"
        exit2=$?
        add_install_dir_to_path "$_install_dir_expr" "$_env_script_path" "$_env_script_path_expr" ".zshrc .zshenv" "sh"
        exit3=$?
        # This path may not exist by default
        ensure mkdir -p "$INFERRED_HOME/.config/fish/conf.d"
        exit4=$?
        add_install_dir_to_path "$_install_dir_expr" "$_fish_env_script_path" "$_fish_env_script_path_expr" ".config/fish/conf.d/$APP_NAME.env.fish" "fish"
        exit5=$?

        if [ "${exit1:-0}" = 1 ] || [ "${exit2:-0}" = 1 ] || [ "${exit3:-0}" = 1 ] || [ "${exit4:-0}" = 1 ] || [ "${exit5:-0}" = 1 ]; then
            _path_updated=1
        fi
    fi

    _laravel_success "Installed Laravel CLI $APP_VERSION to \\`$(_laravel_short_path "$_install_dir")\\`"

    if [ "$_path_updated" = "1" ]; then
        local _source_path
        case "${SHELL:-}" in
            *fish) _source_path="$(_laravel_short_path "$_fish_env_script_path")" ;;
            *) _source_path="$(_laravel_short_path "$_env_script_path")" ;;
        esac
        _laravel_hint "Restart your shell or run \\`source $_source_path\\`"
    fi

    _shadowed_bins="$(check_for_shadowed_bins "$_install_dir" "$_bins")"
    if [ -n "$_shadowed_bins" ] && [ "$_path_updated" = "0" ]; then
        warn "Another \\`laravel\\` binary appears earlier on your PATH."
    fi''',
        "sh install completion",
    )

    # 4. Inject helpers and wire warn/err through minimal styled helpers
    content = replace_exact(
        content,
        '''warn() {
    if [ "0" = "$PRINT_QUIET" ]; then
        local red
        local reset
        red=$(tput setaf 1 2>/dev/null || echo '')
        reset=$(tput sgr0 2>/dev/null || echo '')
        say "${red}WARN${reset}: $1" >&2
    fi
}

err() {
    if [ "0" = "$PRINT_QUIET" ]; then
        local red
        local reset
        red=$(tput setaf 1 2>/dev/null || echo '')
        reset=$(tput sgr0 2>/dev/null || echo '')
        say "${red}ERROR${reset}: $1" >&2
    fi
    exit 1
}''',
        SH_HELPERS.lstrip("\n")
        + '''
warn() {
    _laravel_warn "$1"
}

err() {
    _laravel_error "$1"
    exit 1
}''',
        "sh warn and err helpers",
    )

    path.write_text(content, encoding="utf-8")


def style_powershell(path: Path) -> None:
    content = path.read_text(encoding="utf-8")

    # 1. Start progress indicator before downloading
    content = replace_exact(
        content,
        '  Write-Information "downloading $app_name $app_version ($arch)"',
        '  Show-LaravelProgress "Installing Laravel CLI $app_version..."',
        "ps1 download start",
    )

    # 2. Quiet raw download error lines and propagate clean message
    content = replace_exact(
        content,
        '''    } catch {
      Write-Information "failed to download from $url"
      Write-Information "  $(Get-ExceptionMessage $_.Exception)"
      # keep going, maybe we have backup download URLs
    }''',
        '''    } catch {
      $last_download_error = Get-ExceptionMessage $_.Exception
      Write-Verbose "failed to download from $url"
      Write-Verbose "  $last_download_error"
      # keep going, maybe we have backup download URLs
    }''',
        "ps1 download catch",
    )
    content = replace_exact(
        content,
        '''  if (-not $download_result) {
    throw "failed to download binaries"
  }''',
        '''  if (-not $download_result) {
    if ($last_download_error) {
      throw "couldn't download Laravel CLI $app_version for $arch`n$last_download_error"
    }
    throw "couldn't download Laravel CLI $app_version for $arch"
  }''',
        "ps1 download failure",
    )

    # 3. Quiet raw "installing to" / per-file lines
    content = replace_exact(
        content,
        '  Write-Information "installing to $dest_dir"',
        '  Write-Verbose "installing to $dest_dir"',
        "ps1 installing to",
    )
    content = content.replace(
        '    Write-Information "  $installed_file"',
        '    Write-Verbose "  $installed_file"',
    )

    # 4. Replace "everything's installed!" and PATH message with checkmark + optional PATH hint
    content = replace_exact(
        content,
        '''  Write-Information "everything's installed!"
  if (-not $NoModifyPath) {
    Add-Ci-Path $dest_dir
    if (Add-Path $dest_dir) {
        Write-Information ""
        Write-Information "To add $dest_dir to your PATH, either restart your shell or run:"
        Write-Information ""
        Write-Information "    set Path=$dest_dir;%Path%   (cmd)"
        Write-Information "    `$env:Path = `"$dest_dir;`$env:Path`"   (powershell)"
    }
  }''',
        '''  $path_updated = $false
  if (-not $NoModifyPath) {
    Add-Ci-Path $dest_dir
    if (Add-Path $dest_dir) {
      $path_updated = $true
    }
  }

  $short_dir = Get-LaravelShortPath $dest_dir
  Show-LaravelSuccess "Installed Laravel CLI $app_version to ``$short_dir``"
  if ($path_updated) {
    Show-LaravelHint "Restart your shell or run ```$env:Path = `"$dest_dir;`$env:Path`"``"
  }''',
        "ps1 install completion",
    )

    # 5. Inject helpers and wire top-level catch error through Show-LaravelError
    content = replace_exact(
        content,
        '''# The default interactive handler
try {
  Install-Binary "$Args"
} catch {
  Write-Information $_
  exit 1
}''',
        PS1_HELPERS.lstrip("\n")
        + '''
# The default interactive handler
try {
  Install-Binary "$Args"
} catch {
  Show-LaravelError "$_"
  exit 1
}''',
        "ps1 error handler",
    )

    # Ensure PowerShell installer stays pure ASCII so Windows PowerShell 5.1 `irm | iex` never mojibakes UTF-8.
    content.encode("ascii")
    path.write_text(content, encoding="utf-8")


def main() -> None:
    if len(sys.argv) == 3:
        sh_path, ps1_path = Path(sys.argv[1]), Path(sys.argv[2])
    elif len(sys.argv) == 1:
        sh_path = Path("target/distrib/laravel-cli-installer.sh")
        ps1_path = Path("target/distrib/laravel-cli-installer.ps1")
    else:
        raise SystemExit(f"usage: {sys.argv[0]} [installer.sh installer.ps1]")

    style_shell(sh_path)
    style_powershell(ps1_path)


if __name__ == "__main__":
    main()
