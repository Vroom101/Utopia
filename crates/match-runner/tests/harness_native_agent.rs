//! Test-harness reproducibility: the tests always run a correctly built, current `native-agent`, whatever
//! executables already sit in the Target directory and whichever tests ran before. No Ruleset or Runtime
//! behaviour is exercised here; each test resolves the executable in its own isolated Target directory.

mod common;

use std::path::PathBuf;

use common::agent_binary::{BuildPlan, judge_replies, probe_native_agent, resolve, sha256_file};
use common::{RUNNER, scratch};

fn isolated_plan(label: &str, release: bool) -> BuildPlan {
    let plan = BuildPlan::for_running_test();
    BuildPlan { target_dir: scratch(label).join("target"), release, ..plan }
}

#[test]
fn the_default_plan_targets_the_directory_holding_this_test() {
    let plan = BuildPlan::for_running_test();
    let exe = std::env::current_exe().unwrap();
    assert!(exe.starts_with(&plan.target_dir), "{} is not inside {}", exe.display(), plan.target_dir.display());
    assert_eq!(plan.release, !cfg!(debug_assertions));
}

fn profile_dir(plan: &BuildPlan) -> PathBuf {
    plan.target_dir.join(if plan.release { "release" } else { "debug" })
}

fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

#[test]
fn replies_in_the_legacy_protocol_are_rejected() {
    // The exact frames a legacy 0.8 native Agent produced for retail Seats in the observed failure.
    let legacy = br#"{"id":"17","intent":{"role":"Producer","type":"build"},"schemaVersion":"0.8","turn":"1","type":"INTENT"}
{"id":"18","schemaVersion":"0.8","turn":"1","type":"WAIT"}
"#;
    let error = judge_replies(legacy).unwrap_err();
    assert!(error.contains("0.8/INTENT"), "{error}");
    let retail = br#"{"id":"17","intent":{"type":"build","role":"Trader"},"schemaVersion":"0.9","turn":"1","type":"INTENT"}
{"id":"18","schemaVersion":"0.9","turn":"1","type":"WAIT"}
"#;
    judge_replies(retail).unwrap();
    assert!(judge_replies(b"").is_err());
}

#[test]
fn a_stale_executable_at_the_default_path_is_never_used() {
    let plan = isolated_plan("harness-stale", false);
    let stale = profile_dir(&plan).join(exe("native-agent"));
    std::fs::create_dir_all(stale.parent().unwrap()).unwrap();
    std::fs::copy(RUNNER, &stale).unwrap();
    let stale_sha = sha256_file(&stale).unwrap();

    let resolved = resolve("native-agent", &plan, None).unwrap_or_else(|error| panic!("{error}"));

    let sha = sha256_file(&resolved).unwrap();
    assert_ne!(sha, stale_sha, "resolved the stale executable {} (sha256 {sha})", resolved.display());
    probe_native_agent(&resolved).unwrap_or_else(|error| panic!("{}: {error}", resolved.display()));
    let _ = std::fs::remove_dir_all(&plan.target_dir);
}

#[test]
fn a_missing_executable_is_built_in_the_requested_profile() {
    let plan = isolated_plan("harness-clean", true);
    let resolved = resolve("native-agent", &plan, None).unwrap_or_else(|error| panic!("{error}"));

    assert!(resolved.starts_with(profile_dir(&plan)), "{} is not under {}", resolved.display(), profile_dir(&plan).display());
    assert!(resolved.is_file(), "{}", resolved.display());
    probe_native_agent(&resolved).unwrap_or_else(|error| panic!("{}: {error}", resolved.display()));
    // A conforming prebuilt executable is accepted as an explicit override.
    assert_eq!(resolve("native-agent", &plan, Some(resolved.clone())).unwrap(), resolved);
    let _ = std::fs::remove_dir_all(&plan.target_dir);
}

#[test]
fn an_override_that_does_not_speak_the_retail_protocol_fails_loudly() {
    let plan = isolated_plan("harness-override", false);
    let error = resolve("native-agent", &plan, Some(PathBuf::from(RUNNER)))
        .expect_err("a non-Agent executable must not be accepted as the native Agent");
    assert!(error.contains("does not speak"), "{error}");
    assert!(error.contains(&sha256_file(&PathBuf::from(RUNNER)).unwrap()), "the diagnostic names the executable hash: {error}");
}
