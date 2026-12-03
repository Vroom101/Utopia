use std::process::Command;

#[test]
fn formal_dispatch_refuses_before_reading_inputs() {
    let result = Command::new(env!("CARGO_BIN_EXE_offline-coordinator"))
        .args(["formal", "missing-spec.json", "unused-root"])
        .output().unwrap();
    assert_eq!(result.status.code(), Some(1));
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert!(stderr.contains("FORMAL_EXECUTION_NOT_AUTHORIZED"), "{stderr}");
}
