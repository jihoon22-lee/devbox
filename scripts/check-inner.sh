#!/usr/bin/env bash
# Internal sequence: caller owns the common-dir resource lock and process group.
exec python3 -B "$(dirname "$0")/check-inner.py"
