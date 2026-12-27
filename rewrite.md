# Normal / Ultra rewrite proposals (no entry waits for your confirm)

Normal is lossless: every fact stays (only alignment padding and fixed template sentences go). Ultra is lossy by design. Each entry shows the complete ORIGINAL capture of a real command and the PROPOSED Normal and Ultra on that capture, derived by a script from the capture (squeez does not produce them yet). Status key: `PROPOSED` / `CONFIRMED` / `REJECTED`.

---

## 34. Pipes that only pick lines use the left command's layout — REJECTED

Rejected by the user (2026-12-09): about 55,000 tokens over the whole recorded history (0.15% of tool output) does not pay for a change to command dispatch. Kept for its measurements.

**Rule.** When the last pipe stages only pick or reorder lines (`head`, `tail`, `grep` without `-o`/`-c`, `sort`, `uniq` without `-c`), squeez walks left past them and uses that command's layout. The command itself runs unchanged.

- Turned on only for `grep`, `find` and `ls`. Every other command behaves as today.
- A line the layout does not understand means the whole output is handled as today.
- No total is printed that was counted from the picked lines (Ultra `grep` loses its `N matches in M files` line). `+N` markers stay: they say what squeez cut.
- A stage that changes lines (`awk`, `cut`, `sed`, `wc`, `jq`, ...) stops the walk.

**Measured** on your recorded commands (all projects, Normal, outputs replayed through the installed squeez): `grep` 2133 calls, 309 shorter, 153 KB saved; `find` 87 calls, 49 shorter, 61 KB; `ls` 84 calls, 53 shorter, 8 KB. All other left-hand commands together: 50 KB.

### `grep -rn 'fn matches' src/rewrite | head -12`

ORIGINAL (893 bytes; today both modes print exactly this):

```
src/rewrite/pip_list.rs:56:    fn matches(&self, cmd: &str) -> bool {
src/rewrite/npm_install.rs:88:    fn matches(&self, cmd: &str) -> bool {
src/rewrite/npm_install.rs:783:    fn matches_install_commands_of_the_four_tools() {
src/rewrite/gradle_mvn.rs:53:    fn matches(&self, cmd: &str) -> bool {
src/rewrite/gradle_mvn.rs:269:    fn matches_gradle_and_maven_only() {
src/rewrite/golangci_lint.rs:22:    fn matches(&self, cmd: &str) -> bool {
src/rewrite/golangci_lint.rs:111:    fn matches_golangci_run_only() {
src/rewrite/cargo_test.rs:132:    fn matches(&self, cmd: &str) -> bool {
src/rewrite/cargo_test.rs:1213:    fn matches_cargo_test_with_a_toolchain_or_flags() {
src/rewrite/generic.rs:116:    fn matches_are_capped_and_the_rest_is_counted() {
src/rewrite/git_blame.rs:62:    fn matches(&self, cmd: &str) -> bool {
src/rewrite/tsc.rs:34:    fn matches(&self, cmd: &str) -> bool {
```

PROPOSED Normal (729 bytes):

```
in src/rewrite/
pip_list.rs
  56:    fn matches(&self, cmd: &str) -> bool {
npm_install.rs
  88:    fn matches(&self, cmd: &str) -> bool {
  783:    fn matches_install_commands_of_the_four_tools() {
gradle_mvn.rs
  53:    fn matches(&self, cmd: &str) -> bool {
  269:    fn matches_gradle_and_maven_only() {
golangci_lint.rs
  22:    fn matches(&self, cmd: &str) -> bool {
  111:    fn matches_golangci_run_only() {
cargo_test.rs
  132:    fn matches(&self, cmd: &str) -> bool {
  1213:    fn matches_cargo_test_with_a_toolchain_or_flags() {
generic.rs
  116:    fn matches_are_capped_and_the_rest_is_counted() {
git_blame.rs
  62:    fn matches(&self, cmd: &str) -> bool {
tsc.rs
  34:    fn matches(&self, cmd: &str) -> bool {
```

PROPOSED Ultra (593 bytes, no match-count line):

```
src/rewrite/pip_list.rs: 56 | fn matches(&self, cmd: &str) -> bool {
src/rewrite/npm_install.rs: 88, 783 | fn matches(&self, cmd: &str) -> bool {
src/rewrite/gradle_mvn.rs: 53, 269 | fn matches(&self, cmd: &str) -> bool {
src/rewrite/golangci_lint.rs: 22, 111 | fn matches(&self, cmd: &str) -> bool {
src/rewrite/cargo_test.rs: 132, 1213 | fn matches(&self, cmd: &str) -> bool {
src/rewrite/generic.rs: 116 | fn matches_are_capped_and_the_rest_is_counted() {
src/rewrite/git_blame.rs: 62 | fn matches(&self, cmd: &str) -> bool {
src/rewrite/tsc.rs: 34 | fn matches(&self, cmd: &str) -> bool {
```

### `find src/rewrite -name '*.rs' | sort | head -12`

ORIGINAL (301 bytes; today both modes print exactly this):

```
src/rewrite/apt_list.rs
src/rewrite/biome.rs
src/rewrite/bundle_install.rs
src/rewrite/cargo_build.rs
src/rewrite/cargo_test.rs
src/rewrite/cat_view.rs
src/rewrite/columns.rs
src/rewrite/curl.rs
src/rewrite/docker_build.rs
src/rewrite/docker_inspect.rs
src/rewrite/docker_table.rs
src/rewrite/dpkg.rs
```

PROPOSED Normal (194 bytes):

```
src/rewrite/
  apt_list.rs
  biome.rs
  bundle_install.rs
  cargo_build.rs
  cargo_test.rs
  cat_view.rs
  columns.rs
  curl.rs
  docker_build.rs
  docker_inspect.rs
  docker_table.rs
  dpkg.rs
```

PROPOSED Ultra (194 bytes):

```
src/rewrite/
  apt_list.rs
  biome.rs
  bundle_install.rs
  cargo_build.rs
  cargo_test.rs
  cat_view.rs
  columns.rs
  curl.rs
  docker_build.rs
  docker_inspect.rs
  docker_table.rs
  dpkg.rs
```

### `ls -la src/rewrite | head -12`

ORIGINAL (615 bytes; today both modes print exactly this):

```
total 1052
drwxrwxr-x 2 thanh thanh  4096 Dec  2 16:47 .
drwxrwxr-x 8 thanh thanh  4096 Dec  2 18:51 ..
-rw-rw-r-- 1 thanh thanh 12375 Dec  2 16:50 apt_list.rs
-rw-rw-r-- 1 thanh thanh  7144 Dec  2 11:36 biome.rs
-rw-rw-r-- 1 thanh thanh 14293 Dec  2 12:29 bundle_install.rs
-rw-rw-r-- 1 thanh thanh 33473 Dec  2 13:15 cargo_build.rs
-rw-rw-r-- 1 thanh thanh 46119 Dec  2 15:58 cargo_test.rs
-rw-rw-r-- 1 thanh thanh  3736 Nov 27 17:40 cat_view.rs
-rw-rw-r-- 1 thanh thanh 25690 Dec  2 16:29 columns.rs
-rw-rw-r-- 1 thanh thanh 11534 Dec  2 12:28 curl.rs
-rw-rw-r-- 1 thanh thanh 16132 Dec  2 12:29 docker_build.rs
```

PROPOSED Normal (423 bytes):

```
total 1052 | owner thanh:thanh
d775 2 4096 Dec 2 16:47 .
d775 8 4096 Dec 2 18:51 ..
-664 1 12375 Dec 2 16:50 apt_list.rs
-664 1 7144 Dec 2 11:36 biome.rs
-664 1 14293 Dec 2 12:29 bundle_install.rs
-664 1 33473 Dec 2 13:15 cargo_build.rs
-664 1 46119 Dec 2 15:58 cargo_test.rs
-664 1 3736 Nov 27 17:40 cat_view.rs
-664 1 25690 Dec 2 16:29 columns.rs
-664 1 11534 Dec 2 12:28 curl.rs
-664 1 16132 Dec 2 12:29 docker_build.rs
```

PROPOSED Ultra (161 bytes):

```
apt_list.rs 12K  biome.rs 7.0K  bundle_install.rs 14K  cargo_build.rs 33K  cargo_test.rs 45K  cat_view.rs 3.6K  columns.rs 25K  curl.rs 11K  docker_build.rs 16K
```

---

## Considered and not proposed

- `cat /proc/cpuinfo`, `apt-cache policy`: rare for an agent; today's Ultra already cuts them to 2903 / 1078 bytes.
- `systemctl status`: Ultra is already 166 bytes; Normal could only lose a little indentation.
- `ip addr`, `git diff --stat`: only about 5% to gain.

---

## Fixture builders (entries 25-28)

Each script creates a throw-away project outside the repo and writes the captures; the originals above are their output (paths and times differ, the shape is the same). The jest and node:test captures: in an empty directory with `package.json` `{"name":"demo","version":"1.0.0","scripts":{"test":"jest"}}` (or `"node --test"`), tests as below, `npm install jest@29`, then `npm test`.

```bash
#!/bin/bash
# Throw-away cargo crate: real `cargo test` captures (slow build, stray output, one failure).
set -e
S=$(mktemp -d)
R=/tmp/ctfix
rm -rf $R && mkdir -p $R/src $R/tests && cd $R
cat > Cargo.toml <<'EOF'
[package]
name = "demo"
version = "0.1.0"
edition = "2021"
build = "build.rs"
EOF
printf 'fn main() { std::thread::sleep(std::time::Duration::from_secs(62)); }\n' > build.rs
cat > src/lib.rs <<'EOF'
pub fn add(a: i32, b: i32) -> i32 { a + b }
pub fn div(a: i32, b: i32) -> i32 { a / b }

pub mod parser {
    pub fn parse(s: &str) -> Option<i32> { s.trim().parse().ok() }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test] fn parses_a_number() { assert_eq!(parse(" 42 "), Some(42)); }
        #[test] fn rejects_text() { assert_eq!(parse("x"), None); }
        #[test] fn parses_negative() { assert_eq!(parse("-7"), Some(-7)); }
    }
}

pub mod math {
    #[cfg(test)]
    mod tests {
        use crate::*;
        #[test] fn adds() { assert_eq!(add(2, 3), 5); }
        #[test] fn divides() { assert_eq!(div(6, 3), 2); }
        #[test] #[ignore] fn slow_benchmark() { assert_eq!(add(1, 1), 2); }
    }
}
EOF
cat > tests/it.rs <<'EOF'
#[test]
fn add_through_the_public_api() { assert_eq!(demo::add(1, 2), 3); }

#[test]
fn child_process_prints_to_stdout() {
    // A child that inherits stdout: its line is not captured by the test harness.
    std::process::Command::new("echo").arg("Python 3.8.10").status().unwrap();
    assert_eq!(demo::parser::parse("5"), Some(5));
}
EOF
export CARGO_TARGET_DIR=$R/target
cargo +stable test --offline > $S/ct_pass_slow.raw 2>&1 || true
# failing variant: no sleep, one failing test and a panic message
printf 'fn main() {}\n' > build.rs
sed -i 's/fn divides() { assert_eq!(div(6, 3), 2); }/fn divides() { assert_eq!(div(6, 3), 3); }/' src/lib.rs
cargo +stable test --offline > $S/ct_fail.raw 2>&1 || true
wc -c $S/ct_pass_slow.raw $S/ct_fail.raw

```

```bash
#!/bin/bash
# Throw-away python project: real pytest and unittest captures (pass-with-skips and failing).
S=$(mktemp -d)
R=/tmp/ptfix
rm -rf $R && mkdir -p $R/pkg $R/tests && cd $R
cat > pkg/__init__.py <<'EOF'
def add(a, b):
    return a + b

def parse(s):
    return int(s.strip())

def mean(xs):
    return sum(xs) / len(xs)
EOF
cat > tests/test_calc.py <<'EOF'
import pytest
from pkg import add, parse, mean

def test_add():
    assert add(2, 3) == 5

def test_add_negative():
    assert add(-2, -3) == -5

@pytest.mark.parametrize("text,expected", [("1", 1), (" 2 ", 2), ("-3", -3)])
def test_parse(text, expected):
    assert parse(text) == expected

def test_parse_rejects_text():
    with pytest.raises(ValueError):
        parse("x")

@pytest.mark.skip(reason="not ready")
def test_skipped():
    assert False

def test_mean():
    assert mean([1, 2, 3]) == 2
EOF
cat > tests/test_ut.py <<'EOF'
import unittest
from pkg import add, mean

class AddTests(unittest.TestCase):
    def test_small(self):
        self.assertEqual(add(1, 1), 2)

    def test_large(self):
        self.assertEqual(add(10**6, 1), 1000001)

    @unittest.skip("not ready")
    def test_skipped(self):
        self.fail("never")

class MeanTests(unittest.TestCase):
    def test_mean(self):
        self.assertEqual(mean([2, 4]), 3)

if __name__ == "__main__":
    unittest.main()
EOF
export PYTHONDONTWRITEBYTECODE=1
python3 -m pytest -p no:cacheprovider > $S/py_pytest_pass.raw 2>&1
python3 -m unittest discover -s tests -v > $S/py_ut_pass_v.raw 2>&1
python3 -m unittest discover -s tests > $S/py_ut_pass.raw 2>&1
# failing variant
sed -i 's/assert mean(\[1, 2, 3\]) == 2/assert mean([1, 2, 4]) == 2/; s/assert add(-2, -3) == -5/assert add(-2, -3) == -6/' tests/test_calc.py
sed -i 's/self.assertEqual(mean(\[2, 4\]), 3)/self.assertEqual(mean([2, 4]), 4)/' tests/test_ut.py
python3 -m pytest -p no:cacheprovider > $S/py_pytest_fail.raw 2>&1
python3 -m unittest discover -s tests > $S/py_ut_fail.raw 2>&1
wc -c $S/py_*.raw

```

jest tests (`__tests__/math.test.js`): `add` describe with `adds`, `adds negatives` (the failing one expects -6), a skipped test, and `parse` with two tests; `__tests__/list.test.js`: `sorts`, `reverses`. node:test (`test/math.test.js`): `adds`, `adds negatives` (expects -6), a `parse` describe with `parses a number`, `rejects text` and a skipped test.
