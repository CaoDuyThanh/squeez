//! `terraform plan` / `terraform apply` rewriter (`docs/command-formats.md` section
//! 2.5). The captures under `tests/golden/rewrite/terraform/` are REAL output of
//! terraform 1.11.3 on a scratch configuration of the built-in `terraform_data`
//! resource (no provider download): a create plan and its apply, a mixed plan (one
//! update, one destroy, one create) and its apply, and a plan that fails on an
//! undeclared reference.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, Family, Level};

const FAMILY: &str = "terraform";

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("terraform plan has a family")
}

const CASES: [(&str, &str); 6] = [
    ("plan_create", "terraform plan -no-color -input=false"),
    ("apply_create", "terraform apply -no-color -input=false -auto-approve"),
    ("plan_mixed", "terraform plan -no-color -input=false"),
    ("apply_mixed", "terraform apply -no-color -input=false -auto-approve"),
    ("plan_error", "terraform plan"),
    ("plan_nochange", "terraform plan -no-color -input=false"),
];

#[test]
fn a_plan_with_no_changes_is_exactly_one_line_in_ultra() {
    let cmd = "terraform plan -no-color -input=false";
    let raw = raw_case(FAMILY, "plan_nochange");
    let ultra = family(cmd).render(cmd, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra, vec!["no changes".to_string()]);
}

#[test]
fn every_capture_has_its_golden_and_its_oracles() {
    for (case, cmd) in CASES {
        let raw = raw_case(FAMILY, case);
        let f = family(cmd);
        let normal = f.render(cmd, &raw, Level::Normal).expect("parsable");
        let ultra = f.render(cmd, &raw, Level::Ultra).expect("parsable");
        assert_golden(FAMILY, case, &normal, &ultra);
        assert_normal_lossless(f, cmd, &raw);
        assert_deterministic(f, cmd, &raw);
        assert_never_larger(f, cmd, &raw);
    }
}

// Reason for the change (rewrite.md entry 22): the layout is one line per resource, not
// grouped under `+ create` / `~ update in-place` headings any more.
#[test]
fn the_mixed_plan_has_one_line_per_resource_with_its_changes() {
    let cmd = CASES[2].1;
    let raw = raw_case(FAMILY, "plan_mixed");
    let normal = family(cmd).render(cmd, &raw, Level::Normal).unwrap();
    assert!(normal.iter().any(|l| l == "create terraform_data.api: id=(known after apply) input=\"new\" output=(known after apply)"));
    assert!(normal.iter().any(|l| l.starts_with("update terraform_data.web: input: \"v1\" -> \"v2\", output: ")), "the attribute change is kept");
    assert!(
        normal.iter().any(|l| l.starts_with("destroy terraform_data.logs (because terraform_data.logs is not in configuration): ")),
        "the reason of the destroy is kept"
    );
    assert_eq!(normal.last().unwrap(), "Plan: 1 to add, 1 to change, 1 to destroy.");
}

// Reason for the change (rewrite.md entry 22): the Ultra summary is the footer and the
// addresses by action on one line, not a header and one line per resource.
#[test]
fn ultra_is_the_footer_and_the_addresses_by_action() {
    let cmd = CASES[2].1;
    let raw = raw_case(FAMILY, "plan_mixed");
    let ultra = family(cmd).render(cmd, &raw, Level::Ultra).unwrap();
    assert_eq!(
        ultra,
        vec!["Plan: 1 to add, 1 to change, 1 to destroy | create terraform_data.api | destroy terraform_data.logs | update terraform_data.web"]
    );
    let cmd = CASES[3].1;
    let raw = raw_case(FAMILY, "apply_mixed");
    let ultra = family(cmd).render(cmd, &raw, Level::Ultra).unwrap();
    assert!(ultra[0].starts_with("Apply complete: "), "{ultra:?}");
}

// Reason for the change (rewrite.md entry 22): the failure is one `error file:line: title:
// message` line in Ultra; the code excerpt is not a fact of the error.
#[test]
fn a_failed_plan_keeps_its_title_location_and_message_in_ultra() {
    let cmd = CASES[4].1;
    let raw = raw_case(FAMILY, "plan_error");
    assert_ultra_keeps_failures(
        family(cmd),
        cmd,
        &raw,
        &[
            "error broken.tf:2: Reference to undeclared resource",
            "A managed resource \"terraform_data\" \"nothing_here\" has not been declared in",
            "the root module.",
        ],
    );
    let normal = family(cmd).render(cmd, &raw, Level::Normal).unwrap();
    assert!(normal.iter().any(|l| l == "Error: Reference to undeclared resource"), "the error is verbatim in Normal");
}

#[test]
fn garbage_falls_back_to_the_generic_renderer() {
    let garbage: Vec<String> = vec!["hello".into(), "world".into()];
    assert!(family("terraform plan").render("terraform plan", &garbage, Level::Normal).is_none());
}
