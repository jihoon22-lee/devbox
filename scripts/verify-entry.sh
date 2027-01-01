#!/usr/bin/env bash
# Full checks always use the common verification lock; dogfood may run inside an acceptance owner.
set -euo pipefail
cd "$(dirname "$0")/.."
entry=$1; shift
options=()
if [[ $entry != dogfood ]]; then options=(--wait); source ~/.cargo/env; fi
while (($#)); do
  case "$1" in
    --wait) options+=("$1"); shift ;;
    --lock) [[ $entry == dogfood && $# -ge 2 ]] || exit 2; options+=("$1" "$2"); shift 2 ;;
    --no-lock) exit 2 ;;
    --) shift; break ;;
    *) break ;;
  esac
done
case "$entry" in
  local)
    (($#)) || { echo 'pnpm verify:local -- <command> [arguments...]' >&2; exit 2; }
    options=(--local)
    if [[ -z ${XDG_RUNTIME_DIR:-} && -z ${DBUS_SESSION_BUS_ADDRESS:-} && -S /run/user/$UID/bus ]]; then
      export XDG_RUNTIME_DIR=/run/user/$UID DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$UID/bus
    fi
    # Explicit tool options take precedence over the environment budgets.
    if [[ $1 == cargo || $1 == pnpm || $1 == bash ]]; then
      previous=
      for arg in "$@"; do
        case "$previous" in
          -j|--jobs|--test-threads|--maxWorkers|--max-workers|--workers) [[ $arg == 1 ]] || exit 2 ;;
        esac
        case "$arg" in
          -j1|-j=1|--jobs=1|--test-threads=1|--maxWorkers=1|--max-workers=1|--workers=1) ;;
          -j?*|--jobs=*|--test-threads=*|--maxWorkers=*|--max-workers=*|--workers=*) exit 2 ;;
        esac
        previous=$arg
      done
    fi
    command=("$@")
    case "$* " in
      "pnpm check "|"pnpm run check "|"bash scripts/check.sh ")
        options+=(--wait); command=(bash scripts/check-inner.sh) ;;
      "pnpm --filter app e2e "*|"pnpm --filter app run e2e "*|"bash scripts/e2e.sh "*)
        if [[ $1 == bash ]]; then shift 2; elif [[ $4 == run ]]; then shift 5; else shift 4; fi
        [[ ${1:-} != -- ]] || shift
        options+=(--wait); command=(pnpm --filter app exec playwright test "$@") ;;
      "pnpm exec biome "*|"python3 -B -m unittest "*)
        options+=(--no-lock) ;;
      "pnpm --filter app exec vitest run "*)
        if [[ ${7:-} =~ ^[^-].*\.(test|spec)\.tsx?$ ]]; then options+=(--no-lock); fi ;;
      "pnpm gen ") command=(python3 -B scripts/cargo-activity.py run -p xtask --locked -- gen-ts) ;;
      "cargo test "*|"cargo run "*|"cargo build "*|"cargo check "*|"cargo clippy "*)
        [[ " $* " == *" --message-format"* ]] || command=(python3 -B scripts/cargo-activity.py "${@:2}") ;;
      "pnpm run verify:local "*|"pnpm verify:local "*|"pnpm check "*|"pnpm run check "*|"bash scripts/check.sh "*)
        echo 'Specify a single verification command' >&2; exit 2 ;;
    esac ;;
  check) command=(bash scripts/check-inner.sh); ((${#@} == 0)) || exit 2 ;;
  e2e) command=(pnpm --filter app exec playwright test "$@") ;;
  dogfood) command=(python3 scripts/dogfood.py "$@") ;;
esac
if ((${#options[@]})); then exec python3 scripts/verify-resources.py "${options[@]}" -- "${command[@]}"; fi
exec "${command[@]}"
