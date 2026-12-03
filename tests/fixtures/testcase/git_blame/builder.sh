#!/bin/bash
# Builds the throw-away repositories of the `git blame` rows of tests/testcase.csv
# (rewrite.md entry 19, T-294) and writes each row's original next to a `.command`
# file. Fixed authors, dates and time zone; nothing outside $1 is touched.
#
# usage: builder.sh <outdir>
set -eu
OUT=${1:?usage: builder.sh <outdir>}
rm -rf "$OUT"; mkdir -p "$OUT/home"
export HOME="$OUT/home" TZ=Asia/Bangkok GIT_CONFIG_NOSYSTEM=1 LC_ALL=C.UTF-8
export GIT_AUTHOR_EMAIL=dev@example.test GIT_COMMITTER_EMAIL=dev@example.test

# commit NAME DATE: stage everything and commit with fixed author and dates.
commit() {
  export GIT_AUTHOR_NAME="$1" GIT_AUTHOR_DATE="$2" GIT_COMMITTER_NAME="$1" GIT_COMMITTER_DATE="$2"
  git add -A
  git commit -q -m "change by $1"
}

# ── repo A: three authors over src/a.rs ──────────────────────────────────────
A="$OUT/repo_a"; mkdir -p "$A/src"; cd "$A"
git init -q; git symbolic-ref HEAD refs/heads/main
printf 'fn main() {\n    println!("hello");\n    run();\n}\n' > src/a.rs
commit "Ann Lee" "2020-01-02 10:00:00 +0700"
printf 'fn main() {\n    println!("hello, world");\n    run();\n}\nfn run() {}\n' > src/a.rs
commit "Zoë Ångström" "2021-03-04 09:30:00 +0700"
printf 'fn main() {\n    println!("hello, world");\n    run();\n    helper();\n}\nfn run() {}\n' > src/a.rs
commit "Ben Carter" "2022-06-07 14:05:00 +0700"

# A shallow clone of repo A: depth 2, so the commit before HEAD is a boundary (^).
git clone -q --depth 2 "file://$A" "$OUT/shallow_a"

# ── repo B: one commit, one header per file ──────────────────────────────────
B="$OUT/repo_b"; mkdir -p "$B/src"; cd "$B"
git init -q; git symbolic-ref HEAD refs/heads/main
printf 'fn one() {\n    1\n}\n' > src/one.rs
printf 'fn\tmain()\t{\n\tlet\tx\t=\t1;\n}\n' > src/tabs.rs
printf 'let a = 1;\n\nlet b = 2;\n' > src/empty.rs
{ printf 'let long = "'; printf 'a%.0s' $(seq 1 300); printf '";\n'; } > src/long.rs
commit "Ann Lee" "2020-05-05 11:00:00 +0700"

# Each row: name, the directory to run in, the command (as it is run), and the file
# with the original output.
run() {
  local name="$1" dir="$2"; shift 2
  printf '%s\n' "$*" > "$OUT/$name.command"
  (cd "$dir" && "$@") > "$OUT/$name.original" 2>&1
}
run blame_unicode_author "$A" git blame src/a.rs
run blame_boundary_caret "$OUT/shallow_a" git blame src/a.rs

# The working tree of repo A with one uncommitted line (Not Committed Yet). Its date is
# the file's modification time, fixed here.
printf 'fn main() {\n    println!("hello, world");\n    run();\n    helper(); // TODO\n}\nfn run() {}\n' > "$A/src/a.rs"
touch -d "2026-12-01 18:22:12 +0700" "$A/src/a.rs"
run blame_not_committed "$A" git blame src/a.rs
git -C "$A" checkout -q -- src/a.rs
run blame_one_commit "$B" git blame src/one.rs
run blame_tabs_in_code "$B" git blame src/tabs.rs
run blame_empty_code_line "$B" git blame src/empty.rs
run blame_long_line "$B" git blame src/long.rs
run blame_show_name "$A" git blame -f src/a.rs
run blame_show_email "$A" git blame -e src/a.rs
run blame_suppress_author "$A" git blame -s src/a.rs
run blame_porcelain "$A" git blame --porcelain src/a.rs
echo "built in $OUT"
