#!/bin/bash
# Fixture: /tmp/fixture-C/branch/repo-mixed (built by lib_branch.sh build_mixed; worktree repo-mixed-wt).
# Command recorded: `git branch -a`. Original = its real stdout, written to branch_a_arrow.original.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/lib_branch.sh"
build_mixed
cd "$FX/branch/repo-mixed"
git branch -a > "$HERE/branch_a_arrow.original"
