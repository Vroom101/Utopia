//! Version-anchored retail 0.9 Season inputs and chain integration through the real CLI.
//! Chain facts are never synthesised here; the real local Anvil flow is `tests/anvil.rs`.

mod common;

use common::*;

const P20: &str = "fixtures/golden/retail/ruleset-0.9.p20.json";
const P20_TYPED: &str = "be40ebe16b9adff3fba42a3f1861b07dfd0754813a476b0c83f0197fa87e1efb";

fn p20() -> String {
    workspace_root().join(P20).to_string_lossy().into_owned()
}

fn season_inputs(extra: &[&str]) -> std::process::Output {
    let agent = bins().agent.to_str().unwrap().to_owned();
    let mut args = vec!["season-inputs", "--agent-bin", &agent];
    args.extend_from_slice(extra);
    cli(&args)
}

#[test]
fn retail_season_inputs_bind_the_typed_p20_ruleset_digest() {
    let ruleset = p20();
    let output = season_inputs(&["--economy", "0.9", "--ruleset", &ruleset]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let inputs: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(inputs["rulesetSha256"], format!("0x{P20_TYPED}"));
    for key in ["calibrationReportSha256", "schedulePolicySha256", "baselineSetSha256"] {
        assert_eq!(inputs[key].as_str().unwrap().len(), 66, "{key}");
    }
}

#[test]
fn economy_version_comes_from_the_host_anchor_and_must_match_the_ruleset() {
    let ruleset = p20();
    // A 0.9 Ruleset without the explicit 0.9 anchor is not silently accepted as legacy.
    let unanchored = season_inputs(&["--ruleset", &ruleset]);
    assert!(!unanchored.status.success());
    assert!(String::from_utf8_lossy(&unanchored.stderr).starts_with("ECONOMY_VERSION_MISMATCH:"),
        "{}", String::from_utf8_lossy(&unanchored.stderr));
    // The 0.9 anchor with the committed 0.8 Ruleset is rejected as well.
    let legacy = season_inputs(&["--economy", "0.9"]);
    assert!(!legacy.status.success());
    assert!(String::from_utf8_lossy(&legacy.stderr).starts_with("ECONOMY_VERSION_MISMATCH:"),
        "{}", String::from_utf8_lossy(&legacy.stderr));
}
