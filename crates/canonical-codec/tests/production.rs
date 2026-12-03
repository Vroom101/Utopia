use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

use canonical_codec::{
    B256, derive_baseline_seed, derive_cal_dev_seed, derive_cal_heldout_seed, derive_rng_draw,
    extract_acar1,
};
use serde_json::Value;

struct TempDirectory(PathBuf);

impl TempDirectory {
    fn create() -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "agentcapital-acar-test-{}-{}",
                std::process::id(),
                NEXT_ID.fetch_add(1, Ordering::Relaxed),
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("creating test directory: {err}"),
            }
        }
    }
}

impl Drop for TempDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn vector<'a>(document: &'a Value, group: &str, name: &str) -> &'a Value {
    document[group].as_array().unwrap().iter().find(|item| item["name"] == name).unwrap()
}

fn archive_vector(group: &str, name: &str) -> Vec<u8> {
    let data = serde_json::from_str(include_str!("../../../fixtures/golden/acar1.json")).unwrap();
    hex::decode(vector(&data, group, name)["archive"]["hex"].as_str().unwrap()).unwrap()
}

#[test]
fn extract_checks_namespace_before_creating_destination() {
    let archive = archive_vector("invalidDecode", "portable-case-insensitive-file-directory-prefix");
    let parent = TempDirectory::create();
    let destination = parent.0.join("artifact");
    let failure = extract_acar1(&archive, &destination).unwrap_err();
    assert_eq!(failure.code, "ACAR_PATH_PREFIX_COLLISION");
    assert!(!destination.exists());
}

#[test]
fn extract_preserves_spelling_and_file_bytes_in_a_new_directory() {
    let archive = archive_vector("valid", "sort-modes-empty-and-binary-content");
    let parent = TempDirectory::create();
    let destination = parent.0.join("artifact");
    extract_acar1(&archive, &destination).unwrap();
    assert_eq!(fs::read(destination.join("src/z")).unwrap(), b"\x00\x80\xff");
    assert!(fs::read(destination.join("src/Y")).unwrap().is_empty());
    assert_eq!(fs::read(destination.join("B")).unwrap(), b"hello\n");
    assert!(fs::read(destination.join("a")).unwrap().is_empty());
    let mut spelling: Vec<_> = fs::read_dir(destination.join("src")).unwrap()
        .map(|entry| entry.unwrap().file_name()).collect();
    spelling.sort_unstable();
    assert_eq!(spelling, ["Y", "z"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(destination.join("B")).unwrap().permissions().mode() & 0o777, 0o644);
        assert_eq!(fs::metadata(destination.join("src/z")).unwrap().permissions().mode() & 0o777, 0o755);
    }
    assert_eq!(extract_acar1(&archive, &destination).unwrap_err().code, "ACAR_EXTRACT");
    assert_eq!(fs::read(destination.join("B")).unwrap(), b"hello\n");
}

#[test]
fn baseline_seed_checks_the_exact_identity_pair() {
    let seeds: Value = serde_json::from_str(include_str!("../../../fixtures/golden/seeds.json")).unwrap();
    let final_rosters: Value =
        serde_json::from_str(include_str!("../../../fixtures/golden/final-roster.json")).unwrap();
    let vector = &seeds["valid"][0];
    let baseline = &vector["baseline"];
    let set = &final_rosters["valid"][0]["baselineSet"];
    let scenario = digest(&vector["scenarioSeed"]);
    let artifact = digest(&baseline["artifactSha256"]);
    let tier = baseline["tierId"].as_str().unwrap().parse().unwrap();
    let seat = baseline["seatId"].as_str().unwrap().parse().unwrap();
    assert_eq!(
        derive_baseline_seed(scenario, tier, seat, "Producer", artifact, set).unwrap(),
        digest(&vector["baselineSeed"]),
    );
    assert_eq!(
        derive_baseline_seed(scenario, tier, seat, "Manufacturer", artifact, set).unwrap_err().code,
        "BASELINE_IDENTITY_MISMATCH",
    );
}

fn digest(value: &Value) -> B256 {
    value.as_str().unwrap().parse().unwrap()
}

#[test]
fn rng_and_calibration_seeds_match_golden_digests() {
    let data = serde_json::from_str(include_str!("../../../fixtures/golden/domains.json")).unwrap();
    let rng = vector(&data, "keccak", "RNG");
    let dev = vector(&data, "keccak", "CAL_DEV");
    let held_out = vector(&data, "keccak", "CAL_HELDOUT");
    let seeds: Value = serde_json::from_str(include_str!("../../../fixtures/golden/seeds.json")).unwrap();
    assert_eq!(
        derive_rng_draw(digest(&seeds["valid"][0]["scenarioSeed"]), 7, 60, u32::MAX),
        digest(&rng["digestHex"]),
    );
    assert_eq!(derive_cal_dev_seed(u32::MAX), digest(&dev["digestHex"]));
    assert_eq!(
        derive_cal_heldout_seed(digest(&seeds["valid"][0]["season"]["rulesetSha256"]), 1),
        digest(&held_out["digestHex"]),
    );
}
