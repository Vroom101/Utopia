use std::{
    collections::{HashMap, HashSet},
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
};

use crate::{Result, error, sha256_raw};

const MAGIC: &[u8; 5] = b"ACAR1";
const HEADER_LEN: usize = MAGIC.len() + 4;
const ENTRY_METADATA_LEN: usize = 2 + 1 + 8;
const MAX_PATH: usize = 255;
const MAX_FILES: usize = 256;
const MAX_ARCHIVE: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcarEntry<'a> {
    pub path: &'a str,
    pub mode: u8,
    pub content: &'a [u8],
}

fn validate_entry(path: &str, mode: u8) -> Result<()> {
    let invalid_path = |code| error(code, format!("invalid ACAR1 path {path:?}"));
    let bytes = path.as_bytes();
    let drive_path = bytes.first().is_some_and(u8::is_ascii_alphabetic)
        && bytes.get(1) == Some(&b':');
    if path.is_empty() || path.len() > MAX_PATH || path.starts_with(['/', '\\']) || drive_path
        || path.split('/').any(|segment| matches!(segment, "." | ".."))
    {
        return Err(invalid_path("ACAR_PATH"));
    }
    if path.split('/').any(str::is_empty) {
        return Err(invalid_path("ACAR_PATH_EMPTY_SEGMENT"));
    }
    if path.split('/').any(|segment| segment.ends_with('.')) {
        return Err(invalid_path("ACAR_PATH_TRAILING_DOT"));
    }
    if path.split('/').any(|segment| segment.ends_with(' ')) {
        return Err(invalid_path("ACAR_PATH_TRAILING_SPACE"));
    }
    if !path.bytes().all(|b| b.is_ascii_alphanumeric() || b"._/-".contains(&b)) {
        return Err(invalid_path("ACAR_PATH"));
    }
    if path.split('/').any(reserved_device) {
        return Err(invalid_path("ACAR_PATH_RESERVED_DEVICE"));
    }
    if mode > 1 {
        return Err(error("ACAR_MODE", format!("invalid mode {mode} for {path:?}")));
    }
    Ok(())
}

fn reserved_device(segment: &str) -> bool {
    let base = segment.split('.').next().expect("first segment");
    matches!(
        base.to_ascii_uppercase().as_bytes(),
        b"CON" | b"PRN" | b"AUX" | b"NUL"
            | [b'C', b'O', b'M', b'1'..=b'9'] | [b'L', b'P', b'T', b'1'..=b'9']
    )
}

struct NamespaceEntry<'a> {
    spelling: &'a str,
    file: bool,
    directory: bool,
    case_collision: bool,
}

fn validate_namespace(entries: &[AcarEntry<'_>]) -> Result<()> {
    let mut namespace = HashMap::new();
    let mut seen_files = HashSet::new();
    for entry in entries {
        if !seen_files.insert(entry.path) {
            return Err(error("ACAR_DUPLICATE_PATH", format!("duplicate path {:?}", entry.path)));
        }
        for end in entry.path.match_indices('/').map(|(offset, _)| offset)
            .chain(std::iter::once(entry.path.len()))
        {
            let spelling = &entry.path[..end];
            let is_file = end == entry.path.len();
            let node = namespace.entry(spelling.to_ascii_lowercase()).or_insert(NamespaceEntry {
                spelling, file: false, directory: false, case_collision: false,
            });
            node.file |= is_file;
            node.directory |= !is_file;
            node.case_collision |= node.spelling != spelling;
        }
    }

    // Check the complete namespace so prefix conflicts win even if a case
    // conflict was encountered earlier at the same path.
    let conflict = namespace.iter()
        .filter(|(_, node)| (node.file && node.directory) || node.case_collision)
        .min_by_key(|(path, node)| (!(node.file && node.directory), *path));
    if let Some((path, node)) = conflict {
        let code = if node.file && node.directory {
            "ACAR_PATH_PREFIX_COLLISION"
        } else {
            "ACAR_PATH_CASE_COLLISION"
        };
        return Err(error(code, format!("conflicting paths for {path:?}")));
    }
    Ok(())
}

pub fn encode_acar1(entries: &[AcarEntry<'_>]) -> Result<Vec<u8>> {
    if entries.len() > MAX_FILES {
        return Err(error("ACAR_COUNT_LIMIT", "archive exceeds the file count limit"));
    }
    let mut entries = entries.to_vec();
    entries.sort_unstable_by(|left, right| {
        (left.path, left.mode).cmp(&(right.path, right.mode))
    });
    let mut size = HEADER_LEN;
    for entry in &entries {
        validate_entry(entry.path, entry.mode)?;
        size = size.saturating_add(ENTRY_METADATA_LEN + entry.path.len())
            .saturating_add(entry.content.len());
    }
    validate_namespace(&entries)?;
    if size > MAX_ARCHIVE {
        return Err(error("ACAR_SIZE_LIMIT", "archive exceeds the byte limit"));
    }
    let mut output = Vec::with_capacity(size);
    output.extend_from_slice(MAGIC);
    output.extend_from_slice(&(entries.len() as u32).to_be_bytes());
    for entry in entries {
        output.extend_from_slice(&(entry.path.len() as u16).to_be_bytes());
        output.extend_from_slice(entry.path.as_bytes());
        output.push(entry.mode);
        output.extend_from_slice(&(entry.content.len() as u64).to_be_bytes());
        output.extend_from_slice(entry.content);
    }
    Ok(output)
}

fn take<'a>(data: &mut &'a [u8], len: usize) -> Result<&'a [u8]> {
    let (field, rest) = data.split_at_checked(len)
        .ok_or_else(|| error("ACAR_TRUNCATED", "archive ends inside a field"))?;
    *data = rest;
    Ok(field)
}

fn take_array<const N: usize>(data: &mut &[u8]) -> Result<[u8; N]> {
    Ok(take(data, N)?.try_into().expect("read exact field width"))
}

pub fn decode_acar1(mut archive: &[u8]) -> Result<Vec<AcarEntry<'_>>> {
    if archive.len() > MAX_ARCHIVE {
        return Err(error("ACAR_SIZE_LIMIT", "archive exceeds the byte limit"));
    }
    let header = take(&mut archive, HEADER_LEN)?;
    if &header[..MAGIC.len()] != MAGIC {
        return Err(error("ACAR_MAGIC", "expected the ACAR1 header"));
    }
    let count = u32::from_be_bytes(header[MAGIC.len()..].try_into().expect("header count"));
    if count > MAX_FILES as u32 {
        return Err(error("ACAR_COUNT_LIMIT", "archive exceeds the file count limit"));
    }

    let mut entries = Vec::with_capacity(count as usize);
    let mut seen = HashSet::new();
    let mut previous = None;
    let mut ordered = true;
    for _ in 0..count {
        let path_len = u16::from_be_bytes(take_array(&mut archive)?) as usize;
        let raw = take(&mut archive, path_len)?;
        let [mode] = take_array(&mut archive)?;
        let len = u64::from_be_bytes(take_array(&mut archive)?);
        let path = std::str::from_utf8(raw).map_err(|e| error("UTF8", e.to_string()))?;
        validate_entry(path, mode)?;
        if !seen.insert(path) {
            return Err(error("ACAR_DUPLICATE_PATH", format!("duplicate path {path:?}")));
        }
        ordered &= previous.is_none_or(|previous| previous < path);
        let len = usize::try_from(len).map_err(|_| error("ACAR_TRUNCATED", "content length exceeds archive"))?;
        let content = take(&mut archive, len)?;
        entries.push(AcarEntry { path, mode, content });
        previous = Some(path);
    }
    if !ordered {
        return Err(error("ACAR_PATH_ORDER", "archive paths must be in ascending byte order"));
    }
    if !archive.is_empty() {
        return Err(error("ACAR_TRAILING", "archive has trailing bytes"));
    }
    validate_namespace(&entries)?;
    Ok(entries)
}

pub fn sha256_artifact(archive: &[u8]) -> Result<[u8; 32]> {
    decode_acar1(archive)?;
    Ok(sha256_raw(archive))
}

/// Validate the complete archive, then extract into a new directory.
/// The caller supplies an existing trusted parent and keeps exclusive access
/// to the destination tree for the duration of extraction.
pub fn extract_acar1(archive: &[u8], destination: &Path) -> Result<()> {
    let entries = decode_acar1(archive)?;
    fs::create_dir(destination).map_err(extraction_error)?;
    if let Err(err) = write_entries(&entries, destination) {
        let mut failure = extraction_error(err);
        if let Err(cleanup) = fs::remove_dir_all(destination) {
            failure.reason.push_str(&format!("; cleanup failed: {cleanup}"));
        }
        return Err(failure);
    }
    Ok(())
}

fn extraction_error(err: io::Error) -> crate::CodecError {
    error("ACAR_EXTRACT", err.to_string())
}

fn write_entries(entries: &[AcarEntry<'_>], destination: &Path) -> io::Result<()> {
    let mut created = HashSet::new();
    for entry in entries {
        for (offset, _) in entry.path.match_indices('/') {
            let relative = &entry.path[..offset];
            if created.insert(relative) {
                fs::create_dir(destination.join(relative))?;
            }
        }
        let file_path = destination.join(entry.path);
        let mut file = OpenOptions::new().write(true).create_new(true).open(file_path)?;
        file.write_all(entry.content)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if entry.mode == 0 { 0o644 } else { 0o755 };
            file.set_permissions(fs::Permissions::from_mode(mode))?;
        }
    }
    Ok(())
}
