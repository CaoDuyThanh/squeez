#!/bin/bash
# Fixture: /tmp/fixture-C/branch/repo-mixed (built by lib_branch.sh build_mixed; worktree repo-mixed-wt).
# Command recorded: `git branch -v`. Original = its real stdout, written to branch_v_plain.original.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/lib_branch.sh"
build_mixed
cd "$FX/branch/repo-mixed"
git branch -v > "$HERE/branch_v_plain.original"
