#!/usr/bin/env bash
# Keep the release build intact for diagnostics. The embedded executable retains
# symbols, and the GNU debug link binds it to this exact build's line tables.
set -euo pipefail
input=${1:?expected the built Linux executable}
output=${2:?expected the installer resource path}
debug=${RUNNER_TEMP:?expected a temporary build directory}/devbox-linux.debug
[[ ! -e "$output" && ! -L "$output" && ! -e "$debug" && ! -L "$debug" ]]
objcopy --only-keep-debug "$input" "$debug"
objcopy --strip-debug --add-gnu-debuglink="$debug" "$input" "$output"
[[ -s "$debug" && -x "$output" ]]
