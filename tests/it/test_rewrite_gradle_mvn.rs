//! gradle and maven rewriter (T-266, `docs/command-formats.md` section 2.2):
//! golden renderings and the oracles.
//!
//! Captures under `tests/golden/rewrite/gradle_mvn/`. All three are SYNTHETIC:
//! gradle and mvn are not installed on this machine. They follow the documented
//! output of Gradle 8 and Maven 3.9 (`synthetic_gradle_ok`, `synthetic_gradle_fail`,
//! `synthetic_mvn_fail`).

use crate::common;

use common::rewrite::*;
use squeez::config::{Config, Mode};
use squeez::filter;
use squeez::rewrite::{for_command, generic, render_command, Family, Level};

const FAMILY: &str = "gradle_mvn";
const GRADLE: &str = "./gradlew build";
const MVN: &str = "mvn -q package";

fn family_for(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("the command has a family")
}

fn renders(cmd: &str, raw: &[String]) -> (Vec<String>, Vec<String>) {
    let f = family_for(cmd);
    (
        f.render(cmd, raw, Level::Normal).expect("parsable"),
        f.render(cmd, raw, Level::Ultra).expect("parsable"),
    )
}

#[test]
fn synthetic_gradle_ok_is_one_line_in_ultra() {
    let raw = raw_case(FAMILY, "synthetic_gradle_ok");
    let (normal, ultra) = renders(GRADLE, &raw);
    assert_golden(FAMILY, "synthetic_gradle_ok", &normal, &ultra);

    assert_eq!(ultra, vec!["ok: built | 1s".to_string()]);
    assert!(!normal.iter().any(|l| l.contains("compileJava UP-TO-DATE")), "task progress is dropped");
    assert!(normal.iter().any(|l| l == "BUILD SUCCESSFUL in 1s"));
    assert_normal_lossless(family_for(GRADLE), GRADLE, &raw);
    assert_deterministic(family_for(GRADLE), GRADLE, &raw);
    assert_never_larger(family_for(GRADLE), GRADLE, &raw);
}

#[test]
fn synthetic_gradle_fail_keeps_the_error_the_failed_task_and_the_tail() {
    let raw = raw_case(FAMILY, "synthetic_gradle_fail");
    let (normal, ultra) = renders(GRADLE, &raw);
    assert_golden(FAMILY, "synthetic_gradle_fail", &normal, &ultra);

    assert_ultra_keeps_failures(
        family_for(GRADLE),
        GRADLE,
        &raw,
        &[
            "/work/app/src/main/java/app/App.java:5 error: ';' expected",
            "> Task :app:compileJava FAILED",
            "BUILD FAILED in 2s",
        ],
    );
    assert_normal_lossless(family_for(GRADLE), GRADLE, &raw);
    assert_deterministic(family_for(GRADLE), GRADLE, &raw);
    assert_never_larger(family_for(GRADLE), GRADLE, &raw);
}

#[test]
fn synthetic_mvn_fail_keeps_the_error_the_reason_and_the_time() {
    let raw = raw_case(FAMILY, "synthetic_mvn_fail");
    let (normal, ultra) = renders(MVN, &raw);
    assert_golden(FAMILY, "synthetic_mvn_fail", &normal, &ultra);

    assert_eq!(ultra[0], "/work/app/src/main/java/com/example/App.java:5:17 error: ';' expected");
    assert!(ultra.contains(&"[INFO] BUILD FAILURE".to_string()));
    assert!(ultra.iter().any(|l| l.starts_with("[ERROR] Failed to execute goal")));
    assert!(!normal.iter().any(|l| l.contains("Scanning for projects")), "banners are progress");
    assert!(!normal.iter().any(|l| l.contains("Finished at")), "the clock line is dropped");
    assert!(normal.contains(&"[INFO] Total time:  1.234 s".to_string()), "the time is a fact and is kept");
    assert_normal_lossless(family_for(MVN), MVN, &raw);
    assert_ultra_keeps_failures(family_for(MVN), MVN, &raw, &["App.java:5:17", "';' expected", "BUILD FAILURE"]);
    assert_deterministic(family_for(MVN), MVN, &raw);
    assert_never_larger(family_for(MVN), MVN, &raw);
}

#[test]
fn output_without_a_result_line_is_not_parsed() {
    let garbage = vec!["hello".to_string(), "world".to_string()];
    assert!(squeez::rewrite::gradle_mvn::parse_model(&garbage).is_none());
    assert_eq!(render_command(MVN, &garbage, Level::Normal).unwrap(), generic::render(&garbage, Level::Normal));
    assert_eq!(render_command(MVN, &garbage, Level::Ultra).unwrap(), generic::render(&garbage, Level::Ultra));
}

#[test]
fn the_family_matches_gradle_and_maven_only() {
    use squeez::rewrite::gradle_mvn::GradleMvn;
    use squeez::rewrite::Rewriter;
    for cmd in ["gradle build", "./gradlew test --info", "mvn -q package", "./mvnw clean install"] {
        assert!(Rewriter::matches(&GradleMvn, cmd), "{cmd}");
    }
    for cmd in ["make", "grep gradle build.log"] {
        assert!(!Rewriter::matches(&GradleMvn, cmd), "{cmd}");
    }
}

#[test]
fn filter_compress_uses_the_family_in_both_levels() {
    let raw = raw_case(FAMILY, "synthetic_mvn_fail");
    let normal = filter::compress(MVN, raw.clone(), &Config { mode: Mode::Normal, ..Config::default() });
    let ultra = filter::compress(MVN, raw.clone(), &Config { mode: Mode::Ultra, ..Config::default() });
    assert_eq!(normal, renders(MVN, &raw).0);
    assert_eq!(ultra, renders(MVN, &raw).1);
}
