#!/usr/bin/env bash
# builder.sh -- rebuilds the throw-away fixture repositories under /tmp/fixture-E and
# writes the REAL `git log` output of every kept gitlog row into this script's directory
# as <row>.original.
#
# Deterministic: commit dates are epoch BASE + step*3600 (plus a fixed committer offset
# where a row needs author != committer), identities are fixed, HOME and the system git
# config are cleared, the pager is off, and --date=relative is pinned with
# GIT_TEST_DATE_NOW. Running it twice gives identical repositories and identical originals.
#
# Usage: bash builder.sh        (about 10 seconds; needs git on PATH)
set -eu

E=$(cd "$(dirname "$0")" && pwd)
FX=/tmp/fixture-E
BASE=1767225600          # 2026-01-01T00:00:00Z, step 0
NOW=1769000000           # fixed "now" for --date=relative

export HOME="$FX/home" XDG_CONFIG_HOME="$FX/home/.config" GIT_CONFIG_NOSYSTEM=1
export GIT_PAGER=cat PAGER=cat LC_ALL=C GIT_TEST_DATE_NOW="$NOW"
mkdir -p "$HOME"

ZOE_N="Zoë Ångström"; ZOE_M="zoe@example.test"
BEN_N="Ben Carter";   BEN_M="ben@example.test"
DANA_N="Dana Ruiz";   DANA_M="dana@example.test"
TZS=(+0100 -0500 +0000 +0530)
SUBJECTS=("feat: add export" "fix: handle empty input" "docs: explain config keys" \
  "refactor: split parser" "test: cover layout" "chore: bump helper" "perf: cache lookups" "style: tidy imports")

# ── per-commit state, set by spec() ──────────────────────────────────────────
AN=; AM=; AT=; CN=; CM=; CT=; CD=0; SUBJ=; BODY=; FILES=(); FIXTURE=

# who NAME TZ: sets the author; the committer is the same unless spec() changes it.
who() {
  case $1 in
    ZOE)  AN=$ZOE_N;  AM=$ZOE_M;;
    BEN)  AN=$BEN_N;  AM=$BEN_M;;
    DANA) AN=$DANA_N; AM=$DANA_M;;
  esac
  AT=$2; CN=$AN; CM=$AM; CT=$AT; CD=0
}

# rule P: the default author and timezone for position P.
rule() {
  case $(( ($1 / 5) % 3 )) in
    0) who ZOE "${TZS[$(( $1 % 4 ))]}";;
    1) who BEN "${TZS[$(( $1 % 4 ))]}";;
    *) who DANA "${TZS[$(( $1 % 4 ))]}";;
  esac
}

# spec FIXTURE P: the author, committer, message and files of the commit at listing position P
# (P = 0 is the newest commit, as `git log` prints it).
spec() {
  local fx=$1 p=$2
  SUBJ="${SUBJECTS[$(( p % 8 ))]} #$p"
  BODY=""
  if [ $(( p % 3 )) -eq 1 ]; then
    BODY="Explains step $p.

Second paragraph for step $p."
  fi
  FILES=("src/mod$(( p % 5 )).txt")
  if [ $(( p % 4 )) -eq 0 ] || [ "$p" -eq 1 ]; then FILES+=("docs/notes.txt"); fi
  rule "$p"
  case $fx in
    sample) ;;
    multi)
      case $p in
        0|1|2) who ZOE +0100;;
        3|4|5) who BEN -0500;;
        *)     who DANA +0000;;
      esac;;
    log)
      case $p in
        0) who ZOE +0100
           SUBJ="feat: add café export 日本語"
           BODY="Adds the export for Zoë's café report.";;
        1) who ZOE +0100;;
        2) who ZOE -0500;;
        3|4|5|6) who BEN -0500;;
        203) SUBJ="chore: drop unused flag"; BODY="";;
        205) SUBJ="release: 1.4.0 candidate"; BODY="Ready for review.";;
        206) who DANA +0900
           CN=$BEN_N; CM=$BEN_M; CT=-0500; CD=1800
           SUBJ="fix: keep layout for code blocks"
           BODY=$'Steps:\n  1. run the build\n\tuse a tab here\n    indented by four\n\nNotes end here.';;
      esac;;
    log13)
      case $p in
        0) who ZOE +0100; SUBJ="feat: add café export"; BODY="";;
        1) who BEN -0500;;
        2) who DANA +0000; SUBJ="chore: drop unused flag"; BODY="";;
        3) who BEN +0900;;
      esac;;
    log13_pairs)
      case $p in
        0) who ZOE +0100;;
        1) who BEN -0500;;
        2) who ZOE +0100;;
        3|4) who DANA +0000;;
        5) who BEN -0500;;
      esac;;
    log13_one_pair) who BEN +0000;;
    log13_tz)
      case $p in
        0) who ZOE +0100;;
        *) who ZOE -0500;;
      esac;;
  esac
}

# after_step FIXTURE P: refs that a row needs at a listing position (decorations).
after_step() {
  case "$FIXTURE:$1" in
    log:205)   git tag v1.4.0; git branch -q release/1.4;;
    log13:3)   git tag v0.9.0;;
  esac
}

# set_idents STEP: the author and committer environment for creation step STEP.
set_idents() {
  local epoch=$(( BASE + $1 * 3600 ))
  export GIT_AUTHOR_NAME=$AN GIT_AUTHOR_EMAIL=$AM GIT_AUTHOR_DATE="$epoch $AT"
  export GIT_COMMITTER_NAME=$CN GIT_COMMITTER_EMAIL=$CM GIT_COMMITTER_DATE="$(( epoch + CD )) $CT"
}

# plain_commit P STEP: a commit with a changed file or two, message from SUBJ and BODY.
plain_commit() {
  spec "$FIXTURE" "$1"
  set_idents "$2"
  local f
  for f in "${FILES[@]}"; do
    mkdir -p "$(dirname "$f")"
    echo "step $1 changes $f" >> "$f"
  done
  git add -A
  printf '%s\n' "$SUBJ" > "$FX/msg.txt"
  if [ -n "$BODY" ]; then printf '\n%s\n' "$BODY" >> "$FX/msg.txt"; fi
  git commit -q --allow-empty -F "$FX/msg.txt"
  after_step "$1"
}

in_list() { case " $2 " in *" $1 "*) return 0;; esac; return 1; }

# build FIXTURE N MERGES: N commits; MERGES lists the listing positions of merge commits.
# A merge at M is made of three steps in creation order: the main commit at M+2, a side
# commit at M+1 on branch side<M> (branched from main at M+2), and the merge at M.
build() {
  local fx=$1 n=$2 merges=$3 s p
  FIXTURE=$fx
  rm -rf "$FX/$fx"
  mkdir -p "$FX/$fx"
  cd "$FX/$fx"
  git init -q .
  git symbolic-ref HEAD refs/heads/main
  for (( s = 0; s < n; s++ )); do
    p=$(( n - 1 - s ))
    if in_list "$p" "$merges"; then
      spec "$fx" "$p"; set_idents "$s"
      git checkout -q main
      git merge -q --no-ff -m "Merge side branch for step $p" "side$p"
      git branch -q -D "side$p"
    elif [ "$p" -ge 1 ] && in_list $(( p - 1 )) "$merges"; then
      git checkout -q -b "side$(( p - 1 ))"
      plain_commit "$p" "$s"
    else
      plain_commit "$p" "$s"
    fi
  done
  git checkout -q main
  echo "built $fx: $(git rev-list --count HEAD) commits, $(git rev-list --merges --count HEAD) merges" >&2
}

build sample    10  ""
build multi      8  ""
build log      215  "40 120 200"
build log13    205  "1 100"
build log13_pairs 6 ""
build log13_one_pair 4 ""
build log13_tz   4  ""

# One row per line: <row name>|<fixture>|<git command, run in the fixture>.
# gitlog_signed_gpg_synthetic is not built here: it keeps the original of the old row
# (no gpg key on this machine); see SUMMARY.md.
ROWS=(
"gitlog_sample|sample|git log"
"gitlog_merge|log|git log --skip 200 -n 2"
"gitlog_author_in_middle|log|git log -n 7"
"gitlog_tz_in_middle|log|git log -n 4"
"gitlog_single_commit|log|git log --skip 1 -n 1"
"gitlog_empty_body|log|git log --skip 203 -n 1"
"gitlog_decorated|log|git log --decorate --skip 205 -n 1"
"gitlog_date_iso|log|git log --date=iso --skip 206 -n 2"
"gitlog_date_relative|log|git log --date=relative --skip 205 -n 2"
"gitlog_stat|log|git log --stat -n 2"
"gitlog_patch|log|git log -p -n 1"
"gitlog_oneline|log|git log --oneline --skip 200 -n 3"
"gitlog_graph|log|git log --graph --oneline --skip 200 -n 4"
"gitlog_format_custom|log|git log --format=%h%x20%s --skip 200 -n 3"
"gitlog_unicode_author|log|git log -n 1"
"gitlog_200_commits|log|git log -n 200"
"gitlog_fuller|log|git log --format=fuller --skip 206 -n 1"
"gitlog_multi_author|multi|git log"
"gitlog13_three_pairs|log13_pairs|git log -n 5"
"gitlog13_reappears|log13_pairs|git log -n 6"
"gitlog13_two_tz_one_author|log13_tz|git log -n 3"
"gitlog13_one_pair|log13_one_pair|git log -n 3"
"gitlog13_decorated|log13|git log --decorate -n 4"
"gitlog13_merge|log13|git log -n 4"
"gitlog13_empty_body|log13|git log -n 3"
"gitlog13_stat|log13|git log --stat -n 3"
"gitlog13_unicode_author|log13|git log -n 2"
"gitlog13_200_commits|log13|git log -n 200"
"gitlog13_oneline|log13|git log --oneline -n 4"
"gitlog13_graph|log13|git log --graph --oneline -n 4"
"gitlog13_format_custom|log13|git log --format=%h%x20%s -n 3"
)

for row in "${ROWS[@]}"; do
  IFS='|' read -r name fx cmd <<< "$row"
  ( cd "$FX/$fx" && eval "$cmd" ) > "$E/$name.original"
  echo "$name.original $(wc -c < "$E/$name.original") bytes" >&2
done

# Reference only (not a table row): the real medium output of the commit that the old
# gitlog_indent_and_tab row was about. git expands the tab in a message to spaces here, so
# a literal tab cannot appear in this output; see SUMMARY.md ("Defects seen" / row list).
mkdir -p "$E/extra"
( cd "$FX/log" && git log --skip 206 -n 1 ) > "$E/extra/gitlog_indent_and_tab_real.original"
echo "extra/gitlog_indent_and_tab_real.original $(wc -c < "$E/extra/gitlog_indent_and_tab_real.original") bytes" >&2
