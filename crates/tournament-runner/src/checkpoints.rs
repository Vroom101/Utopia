use std::{collections::BTreeMap, fs, io::ErrorKind, path::Path};

use serde_json::{Value, json};

use crate::{
    attempts::{AttemptOutcome, AttemptRecord, MatchExecutor, ledger_from_json, ledger_to_json, run_stage_with},
    coordinator::CoordinatorError,
    evidence::{EvidenceStore, raw_sha256_hex, write_immutable},
};

pub(crate) struct Checkpoints<'a> {
    pub directory: &'a Path,
    pub store: &'a EvidenceStore,
    pub context: &'a Value,
}

impl Checkpoints<'_> {
    pub fn run(
        &self,
        executor: &mut impl MatchExecutor,
        stage: u8,
        rows: &[Value],
        records: &mut Vec<AttemptRecord>,
        files: &mut BTreeMap<String, Vec<u8>>,
    ) -> Result<Vec<Value>, CoordinatorError> {
        fs::create_dir_all(self.directory).map_err(journal_error)?;
        run_stage_with(stage, rows, records, |row, match_index, attempt| {
            let binding = raw_sha256_hex(json!({"context": self.context, "row": row}).to_string().as_bytes());
            let name = format!("{stage}-{match_index}-{attempt}");
            let checkpoint = self.directory.join(format!("{name}.json"));
            let prefix = format!("matches/{stage}-{match_index}/attempt-{attempt}");
            let load = |bytes: &[u8], files: &mut BTreeMap<String, Vec<u8>>| {
                self.load(bytes, &binding, &prefix, (stage, match_index, attempt), files)
            };
            match fs::read(&checkpoint) {
                Ok(bytes) => return load(&bytes, files),
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(journal_error(error)),
            }
            let reservation = self.directory.join(format!("{name}.started"));
            if !write_immutable(&reservation, binding.as_bytes()).map_err(journal_error)? {
                return match fs::read(&checkpoint) {
                    Ok(bytes) => load(&bytes, files),
                    Err(error) if error.kind() == ErrorKind::NotFound => {
                        Err(CoordinatorError::Journal(format!("attempt {name} started without a checkpoint")))
                    }
                    Err(error) => Err(journal_error(error)),
                };
            }
            let outcome = executor.execute(row, attempt)?;
            let record = AttemptRecord { stage, match_index, attempt, outcome };
            let mut digests = BTreeMap::new();
            for (name, bytes) in executor.evidence(stage, match_index, attempt) {
                if !valid_filename(&name) || digests.contains_key(&name) {
                    return Err(CoordinatorError::Journal(format!("invalid or duplicate attempt evidence name {name:?}")));
                }
                digests.insert(name, self.store.put(&bytes)?);
            }
            let document = json!({"binding": binding, "record": ledger_to_json(&[record]), "files": digests});
            let bytes = document.to_string();
            if !write_immutable(&checkpoint, bytes.as_bytes()).map_err(journal_error)? {
                return Err(CoordinatorError::Journal(format!("attempt {name} checkpoint already exists")));
            }
            load(bytes.as_bytes(), files)
        })
    }

    fn load(
        &self,
        bytes: &[u8],
        binding: &str,
        prefix: &str,
        identity: (u8, u32, u32),
        files: &mut BTreeMap<String, Vec<u8>>,
    ) -> Result<AttemptOutcome, CoordinatorError> {
        let document = canonical_codec::parse_json(bytes)?;
        if document["binding"] != binding {
            return Err(CoordinatorError::ReplacementRejected("attempt inputs"));
        }
        let mut records = ledger_from_json(&document["record"])
            .filter(|records| records.len() == 1)
            .ok_or_else(|| CoordinatorError::Journal("invalid attempt checkpoint".into()))?;
        let record = records.pop().expect("one checkpoint record");
        if (record.stage, record.match_index, record.attempt) != identity {
            return Err(CoordinatorError::ReplacementRejected("attempt identity"));
        }
        let digests = document["files"].as_object()
            .ok_or_else(|| CoordinatorError::Journal("missing attempt evidence index".into()))?;
        for (name, digest) in digests {
            let digest = digest.as_str().filter(|_| valid_filename(name))
                .ok_or_else(|| CoordinatorError::Journal("invalid attempt evidence entry".into()))?;
            files.insert(format!("{prefix}/{name}"), self.store.get(digest)?);
        }
        Ok(record.outcome)
    }
}

fn valid_filename(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':', '\0'])
}

fn journal_error(error: std::io::Error) -> CoordinatorError {
    CoordinatorError::Journal(error.to_string())
}
