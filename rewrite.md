# Normal / Ultra rewrite proposals (no entry waits for your confirm)

Normal is lossless: every fact stays (only alignment padding and fixed template sentences go). Ultra is lossy by design. Each entry shows the complete ORIGINAL capture of a real command and the PROPOSED Normal and Ultra on that capture, derived by a script from the capture (squeez does not produce them yet). Status key: `PROPOSED` / `CONFIRMED` / `REJECTED`.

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
