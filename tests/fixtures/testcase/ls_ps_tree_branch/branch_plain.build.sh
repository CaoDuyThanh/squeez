#!/bin/bash
# Fixture: /tmp/fixture-C/branch/repo-mixed (built by lib_branch.sh build_mixed; worktree repo-mixed-wt).
# Command recorded: `git branch`. Original = its real stdout, written to branch_plain.original.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/lib_branch.sh"
build_mixed
cd "$FX/branch/repo-mixed"
git branch > "$HERE/branch_plain.original"
