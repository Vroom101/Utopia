//! Guards: the Engine and the U1 vectors are exactly the Checkpoint 1 sources.
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::process::Command;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap()
}

#[test]
fn crates_economy_engine_is_byte_identical_to_checkpoint_c3d9046() {
    let status = Command::new("git").current_dir(repo())
        .args(["diff", "--quiet", "c3d9046", "--", "crates/economy-engine"]).status().expect("git must be available");
    assert!(status.success(), "crates/economy-engine differs from c3d9046 (git diff exit code {:?})", status.code());
    let untracked = Command::new("git").current_dir(repo())
        .args(["ls-files", "--others", "--exclude-standard", "crates/economy-engine"]).output().unwrap();
    assert!(untracked.status.success());
    assert!(untracked.stdout.is_empty(), "untracked files under crates/economy-engine: {}", String::from_utf8_lossy(&untracked.stdout));
}

#[test]
fn the_six_vector_files_keep_their_recorded_sha256() {
    let expected = [
        ("contracts/uniswap-v4/test/vectors/swap_vectors.json", "a4965ba999148b8d0b7a0b5602568dbc7e4f965feffcd0594a93f17988038177"),
        ("contracts/uniswap-v4/test/vectors/arithmetic_vectors.json", "54bb4c1e2c506ffeb0ba803e417194d0537d55efee114bafc1c3a514c16eda0d"),
        ("contracts/uniswap-v4/test/vectors/sequence_vectors.json", "7729e92e1ef11752645fa7ca722ce27d77ab1cd033c5b7ee475dcc8f47f65fac"),
        ("contracts/uniswap-v4/test/vectors/shock_vectors.json", "e0ce89165b15b36b6fa82ed5fd1f1d3dde30aafe0cdd2d0c4b0ef692c1ca361d"),
        ("contracts/uniswap-v4/test/vectors/historical/swap_vectors.v0_provisional_exact_out.json", "71c429acc4f74b57e082f79e238b7f4375038abecf1fe197d21bf66d1b806602"),
        ("contracts/uniswap-v4/identity-rs/vectors.json", "6d17429c2bf6d0eab5e79111a70d0f936a96429188c519fd7e0b33ad9c26ab07"),
    ];
    for (path, hash) in expected {
        let bytes = std::fs::read(repo().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert_eq!(hex::encode(Sha256::digest(&bytes)), hash, "{path}");
    }
}
