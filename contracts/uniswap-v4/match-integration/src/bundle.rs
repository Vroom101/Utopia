//! The producer bundle `utopia-contract-match/v1` (shared evidence profile §3). Every file is written once under
//! `<out>/contract-match-v1/`; `bundle.json` lists every other file with its raw SHA-256 and byte length. The
//! producer never writes a field that claims verification result A, B or C; the labels are fixed strings.
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::{canon, sha256_hex, Error, Result};

pub const FORMAT: &str = "utopia-contract-match/v1";
pub const ROOT: &str = "contract-match-v1";

pub struct Bundle {
    pub root: PathBuf,
    files: BTreeMap<String, Vec<u8>>,
}

impl Bundle {
    /// A new, empty bundle folder. An existing bundle is never overwritten.
    pub fn create(out: &Path) -> Result<Self> {
        let root = out.join(ROOT);
        fs::create_dir_all(out)?;
        fs::create_dir(&root).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                Error::new("BUNDLE_EXISTS", format!("{} already exists", root.display()))
            } else {
                e.into()
            }
        })?;
        Ok(Self { root, files: BTreeMap::new() })
    }

    pub fn put(&mut self, path: &str, bytes: Vec<u8>) -> Result<()> {
        if path == "bundle.json" || path.split('/').any(|part| part.is_empty() || part == "..") {
            return Err(Error::new("BUNDLE_PATH", path.to_owned()));
        }
        if self.files.contains_key(path) {
            return Err(Error::new("BUNDLE_PATH", format!("{path} written twice")));
        }
        let target = self.root.join(path);
        fs::create_dir_all(target.parent().expect("bundle file parent"))?;
        fs::write(&target, &bytes)?;
        self.files.insert(path.to_owned(), bytes);
        Ok(())
    }

    /// Canonical (RFC 8785) JSON.
    pub fn put_json(&mut self, path: &str, value: &Value) -> Result<()> {
        self.put(path, canon(value)?)
    }

    pub fn get(&self, path: &str) -> Option<&Vec<u8>> {
        self.files.get(path)
    }

    fn rows<'a>(&'a self, keep: impl Fn(&str) -> bool + 'a) -> Vec<Value> {
        self.files.iter().filter(|(path, _)| keep(path)).map(|(path, bytes)| json!({
            "path": path, "sha256": sha256_hex(bytes), "bytes": bytes.len().to_string(),
        })).collect()
    }

    /// Raw SHA-256 of the canonical listing `{"files":[{path,sha256,bytes}]}` of every file outside `replay/`.
    /// `replay/contract-evidence-ref.json` names this digest as `bundleSha256` (it cannot name `bundle.json`, which
    /// lists the reference itself).
    pub fn core_digest(&self) -> Result<String> {
        Ok(sha256_hex(&canon(&json!({"files": self.rows(|path| !path.starts_with("replay/"))}))?))
    }

    /// Write `bundle.json` over every file written so far (rewritten when more files follow).
    pub fn write_index(&self) -> Result<Value> {
        let index = json!({
            "format": FORMAT, "mode": "CONTRACT_BACKED_LOCAL", "profile": "TRUSTED_LOCAL_RPC", "chainId": "31337",
            "files": self.rows(|_| true),
            "labels": {"execution": "EXECUTION_NOT_VERIFIED", "calibration": "UNCALIBRATED", "ranked": "RANKED_NOT_AUTHORIZED"},
        });
        fs::write(self.root.join("bundle.json"), canon(&index)?)?;
        Ok(index)
    }
}
