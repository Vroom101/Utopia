//! Strict parser for the `utopia-contract-match/v1` bundle index and the bounded directory reader.

use std::collections::BTreeMap;
use std::fs::{self, File, Metadata};
use std::io::Read;
use std::path::Path;

use serde_json::Value;

use crate::{EvidenceFiles, codec};

pub(crate) const INDEX: &str = "bundle.json";
pub(crate) const FORMAT: &str = "utopia-contract-match/v1";
pub(crate) const MODE: &str = "CONTRACT_BACKED_LOCAL";
pub(crate) const PROFILE: &str = "TRUSTED_LOCAL_RPC";

pub(crate) const MAX_FILES: usize = 64;
pub(crate) const MAX_FILE_BYTES: u64 = 64 << 20;
pub(crate) const MAX_TOTAL_BYTES: u64 = 256 << 20;
const MAX_INDEX_BYTES: u64 = 1 << 20;

/// Files the verifier reads. Missing any of them fails closed.
pub(crate) const REQUIRED: [&str; 13] = [
    "match/match-manifest.json", "match/ruleset.json", "match/trace.jsonl", "match/agent-inputs.json",
    "match/observations.json", "match/byte-counters.json", "deployment/manifest.json", "deployment/authorization.json",
    "schedule.json", "settlement/operations.json", "settlement/turns.json", "settlement/completion.json",
    "settlement/journal.jsonl",
];

/// How the external `bundleSha256` anchor authenticated the index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AnchorKind {
    /// Raw SHA-256 of the `bundle.json` bytes.
    Index,
    /// The producer's core digest: raw SHA-256 of the RFC 8785 JSON `{"files":[{path,sha256,bytes}]}` over every listed
    /// file outside `replay/`, in path order. Every input of A, B and C lies outside `replay/`.
    Core,
}

impl AnchorKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Index => "BUNDLE_INDEX_SHA256",
            Self::Core => "BUNDLE_CORE_SHA256",
        }
    }
}

#[derive(Debug)]
pub(crate) struct Bundle {
    pub chain_id: u64,
    pub index_sha256: String,
    pub core_sha256: String,
    pub anchor: AnchorKind,
    pub files: BTreeMap<String, Vec<u8>>,
}

pub(crate) type Failure = (&'static str, String);

fn fail<T>(code: &'static str, locator: impl Into<String>) -> Result<T, Failure> {
    Err((code, locator.into()))
}

pub(crate) fn safe_path(path: &str) -> bool {
    !path.is_empty() && path.len() <= 128
        && path.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_./".contains(&byte))
        && path.split('/').count() <= 4
        && path.split('/').all(|segment| !matches!(segment, "" | "." | "..") && !segment.starts_with('.'))
}

fn exact_keys(value: &Value, keys: &[&str]) -> bool {
    value.as_object().is_some_and(|object| object.len() == keys.len() && keys.iter().all(|key| object.contains_key(*key)))
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(codec::sha256_raw(bytes))
}

/// Whether a set of evidence files is a contract-backed bundle (used to refuse it on the legacy routes).
pub(crate) fn is_contract_bundle(files: &EvidenceFiles) -> bool {
    files.iter().any(|(path, bytes)| (path == INDEX || path.ends_with("/bundle.json")) && declares_contract(bytes))
}

pub(crate) fn declares_contract(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Value>(bytes).is_ok_and(|index| index["format"] == FORMAT)
        || std::str::from_utf8(bytes).is_ok_and(|text| text.contains(FORMAT))
}

/// Parse and authenticate the index against the external anchor, then check every listed file.
pub(crate) fn parse(files: &EvidenceFiles, anchor: &str) -> Result<Bundle, Failure> {
    let Some(index_bytes) = files.get(INDEX) else { return fail("MISSING_BUNDLE_INDEX", INDEX) };
    if index_bytes.len() as u64 > MAX_INDEX_BYTES {
        return fail("BUNDLE_FILE_SIZE_LIMIT", INDEX);
    }
    let index_sha256 = sha256_hex(index_bytes);
    let index = codec::parse_json(index_bytes).map_err(|error| (error.code, INDEX.to_owned()))?;
    if index["format"] != FORMAT || index["mode"] != MODE || index["profile"] != PROFILE {
        return fail("UNSUPPORTED_PROFILE", INDEX);
    }
    if !exact_keys(&index, &["format", "mode", "profile", "chainId", "files", "labels"]) {
        return fail("BUNDLE_SCHEMA", INDEX);
    }
    if index["labels"] != serde_json::json!({"execution": "EXECUTION_NOT_VERIFIED", "calibration": "UNCALIBRATED",
        "ranked": "RANKED_NOT_AUTHORIZED"}) {
        return fail("BUNDLE_SCHEMA", "bundle.json/labels");
    }
    let chain_id = index["chainId"].as_str().and_then(|text| codec::parse_unsigned::<u64>(text).ok())
        .ok_or(("BUNDLE_SCHEMA", "bundle.json/chainId".to_owned()))?;
    let rows = index["files"].as_array().ok_or(("BUNDLE_SCHEMA", "bundle.json/files".to_owned()))?;
    if rows.len() > MAX_FILES {
        return fail("BUNDLE_FILE_SIZE_LIMIT", "bundle.json/files");
    }
    let mut listed = BTreeMap::new();
    let mut total = 0u64;
    for (position, row) in rows.iter().enumerate() {
        let locator = format!("bundle.json/files/{position}");
        if !exact_keys(row, &["path", "sha256", "bytes"]) {
            return fail("BUNDLE_SCHEMA", locator);
        }
        let path = row["path"].as_str().ok_or(("BUNDLE_SCHEMA", locator.clone()))?;
        if !safe_path(path) || path == INDEX {
            return fail("BUNDLE_UNSAFE_PATH", locator);
        }
        let digest = row["sha256"].as_str().filter(|text| text.len() == 64
            && text.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)))
            .ok_or(("BUNDLE_SCHEMA", locator.clone()))?;
        let size = row["bytes"].as_str().and_then(|text| codec::parse_unsigned::<u64>(text).ok())
            .ok_or(("BUNDLE_SCHEMA", locator.clone()))?;
        if size > MAX_FILE_BYTES {
            return fail("BUNDLE_FILE_SIZE_LIMIT", path);
        }
        total = total.saturating_add(size);
        if total > MAX_TOTAL_BYTES {
            return fail("BUNDLE_FILE_SIZE_LIMIT", path);
        }
        let Some(bytes) = files.get(path) else { return fail("MISSING_EVIDENCE_FILE", path) };
        if bytes.len() as u64 != size || sha256_hex(bytes) != digest {
            return fail("EVIDENCE_FILE_HASH", path);
        }
        if listed.insert(path.to_owned(), bytes.clone()).is_some() {
            return fail("BUNDLE_DUPLICATE_PATH", path);
        }
    }
    for path in REQUIRED {
        if !listed.contains_key(path) {
            return fail("MISSING_EVIDENCE_FILE", path);
        }
    }
    let core_rows: Vec<Value> = listed.iter().filter(|(path, _)| !path.starts_with("replay/")).map(|(path, bytes)|
        serde_json::json!({"path": path, "sha256": sha256_hex(bytes), "bytes": bytes.len().to_string()})).collect();
    let core = codec::canonicalize_json(&serde_json::to_vec(&serde_json::json!({"files": core_rows}))
        .map_err(|_| ("BUNDLE_SCHEMA", INDEX.to_owned()))?).map_err(|error| (error.code, INDEX.to_owned()))?;
    let core_sha256 = sha256_hex(&core);
    let anchor = if anchor == index_sha256 { AnchorKind::Index } else if anchor == core_sha256 { AnchorKind::Core }
        else { return fail("BUNDLE_ANCHOR_MISMATCH", INDEX) };
    Ok(Bundle { chain_id, index_sha256, core_sha256, anchor, files: listed })
}

fn ordinary(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    metadata.is_file() && !metadata.file_type().is_symlink()
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, Failure> {
    let locator = path.display().to_string();
    let metadata = fs::symlink_metadata(path).map_err(|_| ("MISSING_EVIDENCE_FILE", locator.clone()))?;
    if !ordinary(&metadata) {
        return fail("BUNDLE_UNSAFE_PATH", locator);
    }
    if metadata.len() > limit {
        return fail("BUNDLE_FILE_SIZE_LIMIT", locator);
    }
    let mut bytes = Vec::new();
    File::open(path).and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|_| ("MISSING_EVIDENCE_FILE", locator.clone()))?;
    if bytes.len() as u64 > limit {
        return fail("BUNDLE_FILE_SIZE_LIMIT", locator);
    }
    Ok(bytes)
}

/// Read `bundle.json` and exactly the files it lists. Files that are not listed are not read.
pub(crate) fn read_directory(root: &Path) -> Result<EvidenceFiles, Failure> {
    let metadata = fs::symlink_metadata(root).map_err(|_| ("MISSING_BUNDLE_INDEX", root.display().to_string()))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return fail("BUNDLE_UNSAFE_PATH", root.display().to_string());
    }
    let index_path = root.join(INDEX);
    if fs::symlink_metadata(&index_path).is_err() {
        return fail("MISSING_BUNDLE_INDEX", INDEX);
    }
    let index_bytes = read_bounded(&index_path, MAX_INDEX_BYTES)?;
    let mut files = EvidenceFiles::new();
    if let Ok(index) = codec::parse_json(&index_bytes)
        && let Some(rows) = index["files"].as_array() {
        for row in rows.iter().take(MAX_FILES) {
            let Some(path) = row["path"].as_str() else { continue };
            if !safe_path(path) || files.contains_key(path) {
                continue; // the strict parser reports it
            }
            let mut full = root.to_path_buf();
            for segment in path.split('/') {
                full.push(segment);
            }
            if let Ok(bytes) = read_bounded(&full, MAX_FILE_BYTES) {
                files.insert(path.to_owned(), bytes);
            }
        }
    }
    files.insert(INDEX.to_owned(), index_bytes);
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn bundle_with(extra: &[(&str, &[u8])]) -> (EvidenceFiles, String) {
        let mut files = EvidenceFiles::new();
        for path in REQUIRED {
            files.insert(path.to_owned(), format!("{{\"path\":\"{path}\"}}").into_bytes());
        }
        for (path, bytes) in extra {
            files.insert((*path).to_owned(), bytes.to_vec());
        }
        let rows: Vec<Value> = files.iter().map(|(path, bytes)| json!({"path": path, "sha256": sha256_hex(bytes),
            "bytes": bytes.len().to_string()})).collect();
        let index = json!({"format": FORMAT, "mode": MODE, "profile": PROFILE, "chainId": "31337", "files": rows,
            "labels": {"execution": "EXECUTION_NOT_VERIFIED", "calibration": "UNCALIBRATED", "ranked": "RANKED_NOT_AUTHORIZED"}});
        let bytes = serde_json::to_vec(&index).unwrap();
        let anchor = sha256_hex(&bytes);
        files.insert(INDEX.to_owned(), bytes);
        (files, anchor)
    }

    fn reindex(files: &mut EvidenceFiles, edit: impl FnOnce(&mut Value)) -> String {
        let mut index: Value = serde_json::from_slice(&files[INDEX]).unwrap();
        edit(&mut index);
        let bytes = serde_json::to_vec(&index).unwrap();
        let anchor = sha256_hex(&bytes);
        files.insert(INDEX.to_owned(), bytes);
        anchor
    }

    fn code(files: &EvidenceFiles, anchor: &str) -> &'static str {
        parse(files, anchor).unwrap_err().0
    }

    #[test]
    fn accepts_a_complete_anchored_index() {
        let (files, anchor) = bundle_with(&[("runtime/gas.json", b"{}")]);
        let bundle = parse(&files, &anchor).unwrap();
        assert_eq!(bundle.chain_id, 31337);
        assert_eq!(bundle.files.len(), REQUIRED.len() + 1);
        assert!(is_contract_bundle(&files));
        assert_eq!(bundle.anchor, AnchorKind::Index);
        // The producer's core digest over the files outside replay/ is also an anchor.
        let core = parse(&files, &bundle.core_sha256).unwrap();
        assert_eq!(core.anchor, AnchorKind::Core);
    }

    #[test]
    fn rejects_missing_index_wrong_anchor_and_unsupported_profile() {
        let (mut files, anchor) = bundle_with(&[]);
        assert_eq!(code(&files, &"0".repeat(64)), "BUNDLE_ANCHOR_MISMATCH");
        for (key, value) in [("format", "utopia-contract-match/v2"), ("mode", "NATIVE"), ("profile", "FULL_EVM")] {
            let mut copy = files.clone();
            let anchor = reindex(&mut copy, |index| index[key] = json!(value));
            assert_eq!(code(&copy, &anchor), "UNSUPPORTED_PROFILE", "{key}");
        }
        files.remove(INDEX);
        assert_eq!(code(&files, &anchor), "MISSING_BUNDLE_INDEX");
    }

    #[test]
    fn rejects_duplicate_and_unknown_keys() {
        let (mut files, _) = bundle_with(&[]);
        let anchor = reindex(&mut files, |index| index["extra"] = json!(1));
        assert_eq!(code(&files, &anchor), "BUNDLE_SCHEMA");
        let (mut files, _) = bundle_with(&[]);
        let text = String::from_utf8(files[INDEX].clone()).unwrap().replacen("\"chainId\":\"31337\"",
            "\"chainId\":\"31337\",\"chainId\":\"1\"", 1);
        let anchor = sha256_hex(text.as_bytes());
        files.insert(INDEX.to_owned(), text.into_bytes());
        assert_eq!(code(&files, &anchor), "DUPLICATE_KEY");
        let (mut files, _) = bundle_with(&[]);
        let anchor = reindex(&mut files, |index| index["files"][0]["mode"] = json!("x"));
        assert_eq!(code(&files, &anchor), "BUNDLE_SCHEMA");
    }

    #[test]
    fn rejects_unsafe_duplicate_unknown_and_mismatched_files() {
        for path in ["../x.json", "/abs.json", "a\\b.json", "match/../x", "match/.hidden", "C:/x.json", "MATCH/x.json"] {
            let (mut files, _) = bundle_with(&[]);
            let anchor = reindex(&mut files, |index| index["files"][0]["path"] = json!(path));
            assert_eq!(code(&files, &anchor), "BUNDLE_UNSAFE_PATH", "{path}");
        }
        let (mut files, _) = bundle_with(&[]);
        let anchor = reindex(&mut files, |index| {
            let first = index["files"][0].clone();
            index["files"].as_array_mut().unwrap().push(first);
        });
        assert_eq!(code(&files, &anchor), "BUNDLE_DUPLICATE_PATH");
        // A listed file outside the profile layout is authenticated but is not an input.
        let (files, anchor) = bundle_with(&[("notes/extra.json", b"{}")]);
        assert!(parse(&files, &anchor).is_ok());
        let (mut files, anchor) = bundle_with(&[]);
        files.insert("schedule.json".to_owned(), b"{\"tampered\":1}".to_vec());
        assert_eq!(code(&files, &anchor), "EVIDENCE_FILE_HASH");
        let (mut files, _) = bundle_with(&[]);
        let anchor = reindex(&mut files, |index| index["files"].as_array_mut().unwrap()
            .retain(|row| row["path"] != "schedule.json"));
        assert_eq!(code(&files, &anchor), "MISSING_EVIDENCE_FILE");
        let (mut files, _) = bundle_with(&[]);
        let anchor = reindex(&mut files, |index| index["files"][0]["bytes"] = json!((MAX_FILE_BYTES + 1).to_string()));
        assert_eq!(code(&files, &anchor), "BUNDLE_FILE_SIZE_LIMIT");
    }

    #[test]
    fn contract_detection_ignores_legacy_bundles() {
        let mut legacy = EvidenceFiles::new();
        legacy.insert("season-manifest.json".to_owned(), b"{}".to_vec());
        assert!(!is_contract_bundle(&legacy));
        legacy.insert("nested/bundle.json".to_owned(), format!("{{\"format\":\"{FORMAT}\"}}").into_bytes());
        assert!(is_contract_bundle(&legacy));
    }
}
