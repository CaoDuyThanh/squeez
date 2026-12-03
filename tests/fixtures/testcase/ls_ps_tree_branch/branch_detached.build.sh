#!/bin/bash
# Fixture: /tmp/fixture-C/branch/repo-detached (built by lib_branch.sh build_detached; HEAD detached).
# Command recorded: `git branch -vv`. Original = its real stdout, written to branch_detached.original.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/lib_branch.sh"
build_detached
cd "$FX/branch/repo-detached"
git branch -vv > "$HERE/branch_detached.original"
