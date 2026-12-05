//! Write-once file publication with fsync discipline, following
//! `crates/match-runner/src/coordinator/storage.rs`: write a temporary sibling with `create_new`,
//! `write_all`, `sync_all`, then rename without replacement, then sync the directory.
use std::fs::File;
use std::io::{Result, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

pub fn temp_name(prefix: &str) -> String {
    format!("{prefix}-{}-{}", std::process::id(), NEXT_TEMP.fetch_add(1, Ordering::Relaxed))
}

fn write_contents(mut file: File, bytes: &[u8]) -> Result<()> {
    file.write_all(bytes)?;
    file.sync_all()
}

/// Publish `bytes` at `path`. Fails if `path` already exists; the existing file is never replaced.
pub fn write_once(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().expect("a published file has a parent");
    let temp: PathBuf = loop {
        let temp = parent.join(temp_name("txn"));
        match File::options().write(true).create_new(true).open(&temp) {
            Ok(file) => {
                write_contents(file, bytes)?;
                break temp;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    };
    if let Err(err) = rename_no_replace(&temp, path) {
        let _ = std::fs::remove_file(&temp);
        return Err(err);
    }
    sync_dir(parent)
}

#[cfg(windows)]
fn rename_no_replace(source: &Path, destination: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
    }
    let from: Vec<u16> = source.as_os_str().encode_wide().chain([0]).collect();
    let to: Vec<u16> = destination.as_os_str().encode_wide().chain([0]).collect();
    // MOVEFILE_WRITE_THROUGH only: no replacement and no copy across volumes.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 8) } != 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(windows))]
fn rename_no_replace(source: &Path, destination: &Path) -> Result<()> {
    // `hard_link` fails when the destination exists, so it is an atomic no-replace publication.
    std::fs::hard_link(source, destination)?;
    std::fs::remove_file(source)
}

pub fn sync_dir(_path: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(_path)?.sync_all()?;
    // Windows relies on flushed file handles and MOVEFILE_WRITE_THROUGH. No directory fsync claim.
    Ok(())
}
