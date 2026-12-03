use super::*;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

fn temp_name(prefix: &str) -> String {
    format!("{prefix}-{}-{}", std::process::id(), NEXT_TEMP.fetch_add(1, Ordering::Relaxed))
}

pub(super) fn unique_dir(parent: &Path, prefix: &str) -> Result<PathBuf> {
    loop {
        let path = parent.join(temp_name(prefix));
        match fs::create_dir(&path) {
            Ok(()) => {
                sync_dir(parent)?;
                return Ok(path);
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err.into()),
        }
    }
}

pub(super) fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    write_contents(File::options().write(true).create_new(true).open(path)?, bytes)?;
    Ok(())
}

fn write_contents(mut file: File, bytes: &[u8]) -> Result<()> {
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

pub(super) fn write_once(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().expect("transaction has a parent");
    let temp = loop {
        let temp = parent.join(temp_name("txn"));
        match File::options().write(true).create_new(true).open(&temp) {
            Ok(file) => {
                write_contents(file, bytes)?;
                break temp;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err.into()),
        }
    };
    publish(&temp, path)
}

pub(super) fn publish(source: &Path, destination: &Path) -> Result<()> {
    if source.parent() != destination.parent() {
        return Err(error("COORDINATOR_STORAGE", "publication requires sibling paths on the same volume"));
    }
    rename_no_replace(source, destination)?;
    sync_dir(destination.parent().expect("publication has a parent"))
}

#[cfg(windows)]
fn rename_no_replace(source: &Path, destination: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
    }
    let from: Vec<_> = source.as_os_str().encode_wide().chain([0]).collect();
    let to: Vec<_> = destination.as_os_str().encode_wide().chain([0]).collect();
    let directory = source.is_dir();
    // MOVEFILE_WRITE_THROUGH only: no replacement and no copy across volumes.
    for delay_ms in [80, 160, 320, 640, 1280, 0] {
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 8) } != 0 {
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        // A reader can briefly prevent Windows from renaming a directory tree.
        // Preserve no-replacement semantics and bound the wait.
        if !directory || delay_ms == 0 || !matches!(error.raw_os_error(), Some(5 | 32))
            || destination.try_exists()?
        {
            return Err(error);
        }
        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
    }
    unreachable!("the last publication attempt has no retry delay")
}

#[cfg(target_os = "linux")]
fn rename_no_replace(source: &Path, destination: &Path) -> std::io::Result<()> {
    use std::ffi::{CString, c_char};
    use std::os::unix::ffi::OsStrExt;
    unsafe extern "C" {
        fn renameat2(old_dir: i32, old: *const c_char, new_dir: i32, new: *const c_char, flags: u32) -> i32;
    }
    let source = CString::new(source.as_os_str().as_bytes())?;
    let destination = CString::new(destination.as_os_str().as_bytes())?;
    if unsafe { renameat2(-100, source.as_ptr(), -100, destination.as_ptr(), 1) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn rename_no_replace(_source: &Path, _destination: &Path) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

pub(super) fn sync_dir(_path: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(_path)?.sync_all()?;
    // Windows uses flushed file handles and MOVEFILE_WRITE_THROUGH. No Unix directory fsync claim.
    Ok(())
}
