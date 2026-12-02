#!/bin/sh
# Inserts scripts/pre-install.sh into dist's generated shell installer, just before the line that
# runs the install. `.github/workflows/release.yml` runs it after `dist build`.
set -eu

installer="$1"
run='download_binary_and_run_installer "$@" || exit 1'

if [ "$(tail -n 1 "$installer")" != "$run" ]; then
    echo "$installer no longer ends with \`$run\`; update scripts/add-pre-install.sh" >&2
    exit 1
fi

{
    sed '$d' "$installer"
    cat "$(dirname "$0")/pre-install.sh"
    echo "$run"
} >"$installer.new"
mv "$installer.new" "$installer"
