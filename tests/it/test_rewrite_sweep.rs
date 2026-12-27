//! Property sweep over the whole pipeline (T-272). For every command and every
//! input, in both modes: a non-blank input never gives a blank output, no output
//! is larger than its input, and Ultra is never larger than Normal.
//!
//! The commands are the families' own matches plus one non-listed subcommand per
//! family (terraform version, docker compose up, cargo run, ...), so the
//! fallback paths are covered too. The inputs are garbage, a terraform version
//! banner, a blank and a one-character input, and every bench fixture under
//! 200 KB.

use crate::common;
use squeez::config::{Config, Mode};
use common::text_lines;
use squeez::filter::compress;
use squeez::strategies::normal::bytes;

const COMMANDS: &[&str] = &[
    "terraform plan", "terraform apply", "terraform destroy", "terraform version",
    "terraform init", "terraform validate", "terraform output", "terraform fmt", "tofu plan",
    "docker ps", "docker images", "docker logs app", "docker build .", "docker compose up",
    "kubectl get pods", "kubectl describe pod x", "kubectl logs x",
    "git status", "git log --oneline", "git diff", "git show HEAD", "git blame src/x.rs",
    "git push origin main", "git stash list",
    "cargo test", "cargo build", "cargo clippy", "cargo run", "cargo +stable test --lib",
    "npm run build", "npm test", "npm install", "pnpm install", "yarn add x",
    "pytest", "jest", "vitest run", "go test ./...", "go build ./...", "gcc main.c", "make",
    "tsc --noEmit", "eslint .", "ruff check .", "ruff format .", "mypy src",
    "golangci-lint run", "shellcheck x.sh", "biome check .", "pip install requests",
    "bundle install", "xcodebuild build", "gradle build", "mvn test", "cmake ..",
    "cat file.txt", "head -n 5 file.txt", "ls -la", "ls", "find . -name x", "grep -r foo .",
    "rg foo", "tree -L 2 src", "du -sh .", "df -h", "ps aux", "env", "lsof -i",
    "curl http://x", "wget http://x", "http GET x", "jq . data.json", "yq . x.yaml",
    "helm list", "systemctl status nginx", "ping -c 1 x", "rsync -a a b",
    "psql -c 'select 1'", "mysql -e 'select 1'", "node x.js", "python3 x.py", "ruby x.rb",
    "gh pr list", "aws s3 ls", "gcloud compute instances list", "az pipelines runs show",
    "wrangler dev", "next build", "vite build", "playwright test", "unknown-tool --flag", "",
];



fn config(mode: Mode) -> Config {
    Config { mode, ..Config::default() }
}

fn inputs() -> Vec<(String, Vec<String>)> {
    let mut v = vec![
        ("garbage".to_string(), text_lines("hello world\nsomething went wrong: error 42\n")),
        ("terraform banner".to_string(), text_lines("Terraform v1.11.3\non linux_amd64\n")),
        ("blank".to_string(), text_lines("   \n\n")),
        ("one char".to_string(), text_lines("x")),
    ];
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("bench/fixtures");
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .expect("bench/fixtures")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .collect();
    paths.sort();
    for path in paths {
        let Ok(bytes) = std::fs::read(&path) else { continue };
        if bytes.len() > 200_000 {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        v.push((path.file_name().unwrap().to_string_lossy().into_owned(), text_lines(&text)));
    }
    v
}

#[test]
fn every_command_and_input_obeys_the_size_and_content_rules() {
    let inputs = inputs();
    let mut violations = Vec::new();
    for cmd in COMMANDS {
        for (name, input) in &inputs {
            let raw = bytes(input);
            let has_text = input.iter().any(|l| !l.trim().is_empty());
            let normal = compress(cmd, input.clone(), &config(Mode::Normal));
            let ultra = compress(cmd, input.clone(), &config(Mode::Ultra));
            for (label, out) in [("normal", &normal), ("ultra", &ultra)] {
                let blank = out.iter().all(|l| l.trim().is_empty());
                if has_text && blank {
                    violations.push(format!("{cmd:?} / {name} / {label}: empty output"));
                }
                if bytes(out) > raw {
                    violations.push(format!("{cmd:?} / {name} / {label}: {} bytes, input {raw}", bytes(out)));
                }
            }
            if bytes(&ultra) > bytes(&normal) {
                violations.push(format!(
                    "{cmd:?} / {name} / ultra: {} bytes, normal {}",
                    bytes(&ultra),
                    bytes(&normal)
                ));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "{} violations:\n{}",
        violations.len(),
        violations.iter().take(60).cloned().collect::<Vec<_>>().join("\n")
    );
}

// Reason for the change (rewrite.md entry 22): Ultra cuts the platform, so it is one line;
// Normal joins the platform onto the version line, which is the same size as the two
// lines, and the shared guard (never larger than the input) keeps the input as it is.
#[test]
fn terraform_version_without_a_notice_is_one_line_in_ultra_and_the_input_in_normal() {
    let input = text_lines("Terraform v1.11.3\non linux_amd64\n");
    let normal = compress("terraform version", input.clone(), &config(Mode::Normal));
    assert_eq!(normal, input, "the joined line is not smaller, so the guard keeps the input");
    let ultra = compress("terraform version", input, &config(Mode::Ultra));
    assert_eq!(ultra, vec!["Terraform v1.11.3".to_string()]);
}

#[test]
fn small_json_array_ultra_is_no_larger_than_normal() {
    // Three items: the Ultra shape line plus the items is larger than the Normal
    // table, so the guard ships the Normal rendering.
    let input = text_lines("[\n  {\"id\": 1, \"name\": \"a\"},\n  {\"id\": 2, \"name\": \"b\"},\n  {\"id\": 3, \"name\": \"c\"}\n]\n");
    let normal = compress("jq . data.json", input.clone(), &config(Mode::Normal));
    let ultra = compress("jq . data.json", input, &config(Mode::Ultra));
    assert!(bytes(&ultra) <= bytes(&normal), "ultra {} > normal {}", bytes(&ultra), bytes(&normal));
}
