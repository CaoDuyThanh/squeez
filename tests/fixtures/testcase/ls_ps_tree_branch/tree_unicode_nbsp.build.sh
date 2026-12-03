#!/bin/bash
# Fixture /tmp/fixture-C/tree-nbsp/ (fixed contents). Under LC_ALL=C.UTF-8 tree 1.8.0
# prints UTF-8 box characters and a no-break space (C2 A0) after each vertical bar.
# Command recorded: `tree -L 2 .`
set -eu
export LC_ALL=C.UTF-8
HERE=$(cd "$(dirname "$0")" && pwd)
P=/tmp/fixture-C/tree-nbsp
rm -rf "$P"; mkdir -p "$P/src/app" "$P/tests/unit" "$P/docs"; umask 022
printf 'fn main() {}\n' > "$P/src/main.rs"
printf 'pub mod app;\n' > "$P/src/app/mod.rs"
printf '#[test] fn t() {}\n' > "$P/tests/unit/t.rs"
printf '# readme\n' > "$P/docs/README.md"
printf '[package]\n' > "$P/Cargo.toml"
cd "$P"
tree -L 2 . > "$HERE/tree_unicode_nbsp.original"
