# T-302: builds the gitlog_ultra_cap fixture (the 30-commit repo of the former rewrite.md entry 23).
# Usage: bash build_cap_fixture.sh > fixture.txt   (then git log of the repo it prints the original)
#!/bin/bash
# Throw-away repo with 30 commits, two authors, fixed dates. Output: git log (default format).
set -e
R=$(mktemp -d)/repo
rm -rf $R && mkdir -p $R && cd $R
git init -q .
git config commit.gpgsign false
subjects=(
 "init: project skeleton" "feat(parser): read the header" "fix(parser): empty input" "feat(cli): add --verbose"
 "docs: usage section" "feat(cli): add --quiet" "test: parser edge cases" "refactor(parser): split the reader"
 "fix(cli): exit code on error" "feat(io): buffered output" "perf(io): avoid a copy" "chore: bump the lockfile"
 "feat(config): read config.ini" "fix(config): trailing spaces" "docs: config keys" "test: config round trip"
 "feat(cache): add a small cache" "fix(cache): evict the oldest" "refactor(cache): rename the type" "feat(log): timestamps"
 "fix(log): flush on exit" "docs: changelog" "feat(net): retry once" "fix(net): timeout of 5s"
 "test: net retry" "chore: format the tree" "feat(api): list endpoint" "fix(api): page size" "docs: api examples" "release: v0.2.0"
)
for i in "${!subjects[@]}"; do
  n=$((i+1))
  if [ $((n % 3)) -eq 0 ]; then who="Mai Tran"; mail="mai@example.com"; else who="Thanh Cao"; mail="thanh@example.com"; fi
  d=$(printf '2026-11-%02dT10:%02d:00+0700' $((1 + i * 28 / 30)) $((i % 60)))
  echo "line $n" >> file.txt
  git add file.txt
  GIT_AUTHOR_NAME="$who" GIT_AUTHOR_EMAIL="$mail" GIT_COMMITTER_NAME="$who" GIT_COMMITTER_EMAIL="$mail" \
  GIT_AUTHOR_DATE="$d" GIT_COMMITTER_DATE="$d" git commit -q -m "${subjects[$i]}"
done
git log
