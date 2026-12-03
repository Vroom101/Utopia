//! Retrievable, content-bound local evidence.
//!
//! Every file is stored under the raw SHA-256 of its exact bytes. A typed commitment (the digest the
//! registry holds) is bound to its manifest bytes by a binding file, and retrieval re-derives the typed
//! digest from the bytes, so a swapped or edited file is detected rather than trusted.
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use canonical_codec::{canonicalize_json, sha256_json, sha256_raw};
use serde_json::{Value, json};

#[derive(Debug, Eq, PartialEq)]
pub enum EvidenceError {
    Missing(String),
    Tampered { expected: String, actual: String },
    ManifestInvalid(String),
    Io(String),
}

impl From<io::Error> for EvidenceError {
    fn from(error: io::Error) -> Self {
        EvidenceError::Io(error.to_string())
    }
}

pub fn raw_sha256_hex(bytes: &[u8]) -> String {
    hex::encode(sha256_raw(bytes))
}

/// Typed digest of an Evidence Manifest document (`AGENTCAPITAL_EVIDENCE_MANIFEST_V1`).
pub fn evidence_manifest_digest(bytes: &[u8]) -> Result<String, EvidenceError> {
    let version = canonical_codec::parse_json(bytes)
        .map_err(|error| EvidenceError::ManifestInvalid(error.reason))?;
    let hash = if version["schemaVersion"] == "0.9" {
        sha256_json::retail("EVIDENCE_MANIFEST", "evidence-manifest", bytes, "0.9")
    } else {
        sha256_json("EVIDENCE_MANIFEST", "evidence-manifest", bytes)
    };
    hash
        .map(hex::encode)
        .map_err(|error| EvidenceError::ManifestInvalid(format!("{}: {}", error.code, error.reason)))
}

/// Builds the Evidence Manifest document: files sorted by UTF-8 path bytes, each hashed by exact bytes.
pub fn manifest_for(files: &BTreeMap<String, Vec<u8>>) -> Value {
    let entries: Vec<_> = files.iter().map(|(path, bytes)| json!({"path": path, "sha256": raw_sha256_hex(bytes)})).collect();
    json!({"schemaVersion": "0.8", "files": entries})
}

pub struct EvidenceStore {
    root: PathBuf,
}

impl EvidenceStore {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, EvidenceError> {
        let root = root.into();
        fs::create_dir_all(root.join("sha256"))?;
        fs::create_dir_all(root.join("bindings"))?;
        Ok(Self { root })
    }

    fn blob(&self, sha: &str) -> PathBuf {
        self.root.join("sha256").join(sha)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Stores bytes under their raw SHA-256 and returns it. Publishing the same bytes twice is a no-op;
    /// an existing blob whose bytes differ from its name is reported instead of overwritten.
    pub fn put(&self, bytes: &[u8]) -> Result<String, EvidenceError> {
        let sha = raw_sha256_hex(bytes);
        let path = self.blob(&sha);
        if !write_immutable(&path, bytes)? {
            self.get(&sha)?;
        }
        Ok(sha)
    }

    pub fn get(&self, sha: &str) -> Result<Vec<u8>, EvidenceError> {
        check_digest(sha)?;
        let bytes = fs::read(self.blob(sha)).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => EvidenceError::Missing(sha.to_string()),
            _ => EvidenceError::Io(error.to_string()),
        })?;
        let actual = raw_sha256_hex(&bytes);
        if actual != sha {
            return Err(EvidenceError::Tampered { expected: sha.to_string(), actual });
        }
        Ok(bytes)
    }

    /// Local retrieval address for a published blob (`file:` URI, not a hosting claim).
    pub fn uri(&self, sha: &str) -> String {
        format!("file:sha256/{sha}")
    }

    pub fn get_uri(&self, uri: &str) -> Result<Vec<u8>, EvidenceError> {
        let digest = uri.strip_prefix("file:sha256/")
            .ok_or_else(|| EvidenceError::ManifestInvalid("unknown local evidence URI".into()))?;
        self.get(digest)
    }

    /// Binds the typed commitment held on chain to the raw blob that carries the manifest.
    pub fn bind_manifest(&self, typed_digest: &str, manifest_bytes: &[u8]) -> Result<(), EvidenceError> {
        if evidence_manifest_digest(manifest_bytes)? != typed_digest {
            return Err(EvidenceError::ManifestInvalid("typed digest does not match the manifest bytes".into()));
        }
        let sha = self.put(manifest_bytes)?;
        let path = self.root.join("bindings").join(typed_digest);
        if !write_immutable(&path, sha.as_bytes())? {
            let existing = fs::read_to_string(&path)?;
            if existing != sha {
                return Err(EvidenceError::Tampered { expected: sha, actual: existing });
            }
        }
        Ok(())
    }

    /// Publishes a complete bundle: every file, then the manifest, and returns the typed commitment.
    pub fn publish_bundle(&self, files: &BTreeMap<String, Vec<u8>>) -> Result<(String, Vec<u8>), EvidenceError> {
        self.publish_versioned_bundle(files, "0.8")
    }

    pub fn publish_versioned_bundle(&self, files: &BTreeMap<String, Vec<u8>>, version: &str) -> Result<(String, Vec<u8>), EvidenceError> {
        if files.contains_key("evidence-manifest.json") || files.contains_key("publication-manifest.json") {
            return Err(EvidenceError::ManifestInvalid("external manifests cannot be predecessors".into()));
        }
        let mut document = manifest_for(files);
        document["schemaVersion"] = json!(version);
        let manifest = canonicalize_json(document.to_string().as_bytes())
            .map_err(|error| EvidenceError::ManifestInvalid(error.reason))?;
        let typed = evidence_manifest_digest(&manifest)?;
        for bytes in files.values() {
            self.put(bytes)?;
        }
        self.bind_manifest(&typed, &manifest)?;
        Ok((typed, manifest))
    }

    /// The verified manifest bytes bound to a typed commitment.
    pub fn retrieve_bundle_manifest(&self, typed_digest: &str) -> Result<Vec<u8>, EvidenceError> {
        check_digest(typed_digest)?;
        let sha = fs::read_to_string(self.root.join("bindings").join(typed_digest))
            .map_err(|error| match error.kind() {
                io::ErrorKind::NotFound => EvidenceError::Missing(format!("binding {typed_digest}")),
                _ => error.into(),
            })?;
        let bytes = self.get(&sha)?;
        let actual = evidence_manifest_digest(&bytes)?;
        if actual != typed_digest {
            return Err(EvidenceError::Tampered { expected: typed_digest.to_string(), actual });
        }
        Ok(bytes)
    }

    /// Retrieves a bundle by the typed commitment alone and verifies every listed file.
    /// Returns the files by path. Any absent or altered file fails the whole bundle.
    pub fn retrieve_bundle(&self, typed_digest: &str) -> Result<BTreeMap<String, Vec<u8>>, EvidenceError> {
        let manifest_bytes = self.retrieve_bundle_manifest(typed_digest)?;
        let manifest: Value = serde_json::from_slice(&manifest_bytes)
            .map_err(|error| EvidenceError::ManifestInvalid(error.to_string()))?;
        let mut files = BTreeMap::new();
        let mut previous: Option<String> = None;
        for entry in manifest["files"].as_array().ok_or_else(|| EvidenceError::ManifestInvalid("files".into()))? {
            let path = entry["path"].as_str().ok_or_else(|| EvidenceError::ManifestInvalid("path".into()))?;
            let sha = entry["sha256"].as_str().ok_or_else(|| EvidenceError::ManifestInvalid("sha256".into()))?;
            if previous.as_deref().is_some_and(|prior| prior.as_bytes() >= path.as_bytes()) {
                return Err(EvidenceError::ManifestInvalid(format!("files are not strictly ordered at {path}")));
            }
            previous = Some(path.to_string());
            files.insert(path.to_string(), self.get(sha)?);
        }
        Ok(files)
    }
}

pub(crate) fn write_immutable(path: &Path, bytes: &[u8]) -> io::Result<bool> {
    if path.try_exists()? {
        return Ok(false);
    }
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_extension(format!("{}.{}.tmp", std::process::id(), id));
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&temporary)?;
    let written = file.write_all(bytes);
    drop(file);
    let result = written.and_then(|()| match fs::hard_link(&temporary, path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    });
    let cleanup = fs::remove_file(temporary);
    result.and_then(|created| cleanup.map(|()| created))
}

fn check_digest(digest: &str) -> Result<(), EvidenceError> {
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return Err(EvidenceError::ManifestInvalid("expected lowercase SHA-256 digest".into()));
    }
    Ok(())
}
