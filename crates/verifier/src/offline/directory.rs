use std::{
    fs::{self, File, Metadata},
    io::Read,
    path::Path,
};

use super::*;

const MAX_FILE_BYTES: u64 = 8 << 20;
const MAX_ENTRIES: usize = 16_384;

fn ordinary_entry(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return false; // Includes junctions and other reparse points.
        }
    }
    metadata.is_file() || metadata.is_dir()
}

fn scan(root: &Path, prefix: &str, depth: u8, remaining: &mut usize, paths: &mut BTreeSet<String>) -> Result<()> {
    for entry in fs::read_dir(root).map_err(|_| "OFFLINE_DIRECTORY_IO")? {
        check(*remaining > 0, "OFFLINE_DIRECTORY_LIMIT")?;
        *remaining -= 1;
        let entry = entry.map_err(|_| "OFFLINE_DIRECTORY_IO")?;
        let name = entry.file_name();
        let name = name.to_str().ok_or("OFFLINE_NAMESPACE_PATH")?;
        let path = format!("{prefix}/{name}");
        check(relative_path(&path), "OFFLINE_NAMESPACE_PATH")?;
        let metadata = fs::symlink_metadata(entry.path()).map_err(|_| "OFFLINE_DIRECTORY_IO")?;
        check(ordinary_entry(&metadata), "OFFLINE_NAMESPACE_PATH")?;
        if metadata.is_dir() {
            check(depth < 5, "OFFLINE_NAMESPACE_PATH")?;
            scan(&entry.path(), &path, depth + 1, remaining, paths)?;
        } else {
            check(paths.insert(path), "DUPLICATE_KEY")?;
        }
    }
    Ok(())
}

fn read(root: &Path, path: &str) -> Result<Cow<'static, [u8]>> {
    let relative = path.strip_prefix("offline-calibration/").ok_or("OFFLINE_NAMESPACE_PATH")?;
    let path = root.join(relative);
    let metadata = fs::symlink_metadata(&path).map_err(|_| "OFFLINE_DIRECTORY_IO")?;
    check(ordinary_entry(&metadata) && metadata.is_file(), "OFFLINE_NAMESPACE_PATH")?;
    check(metadata.len() <= MAX_FILE_BYTES, "OFFLINE_FILE_SIZE_LIMIT")?;
    let mut bytes = Vec::new();
    File::open(path).and_then(|file| file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|_| "OFFLINE_DIRECTORY_IO")?;
    check(bytes.len() as u64 <= MAX_FILE_BYTES, "OFFLINE_FILE_SIZE_LIMIT")?;
    Ok(Cow::Owned(bytes))
}

/// Run the offline operation over an immutable delivered directory with the
/// same plan and inventory anchors and evidence documents as the JSON transport.
pub fn verify_offline_directory(root: &Path, plan_anchor: &str, inventory_anchor: &str) -> Value {
    let mut timings = Timings::default();
    let result = (|| {
        check(hex64(plan_anchor), "OFFLINE_PLAN_MISMATCH")?;
        check(hex64(inventory_anchor), "OFFLINE_INVENTORY_MISMATCH")?;
        let metadata = fs::symlink_metadata(root).map_err(|_| "OFFLINE_DIRECTORY_IO")?;
        check(ordinary_entry(&metadata) && metadata.is_dir(), "OFFLINE_NAMESPACE_PATH")?;
        let mut paths = BTreeSet::new();
        let mut remaining = MAX_ENTRIES;
        scan(root, "offline-calibration", 0, &mut remaining, &mut paths)?;
        run(paths.iter().map(String::as_str).collect(), |path| read(root, path), plan_anchor,
            Some(inventory_anchor), &mut timings)
    })();
    if std::env::var_os("AGENTCAPITAL_VERIFIER_TIMINGS").is_some() {
        eprintln!("PHASEC evidence_json_and_trace_validation {}", timings.parse.as_nanos());
        eprintln!("PHASEC replay {}", timings.replay.as_nanos());
        eprintln!("PHASEC reconciliation {}", timings.reconciliation.as_nanos());
    }
    finish(result)
}
