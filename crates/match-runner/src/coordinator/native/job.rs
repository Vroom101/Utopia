//! Supervised Windows worker trees. The worker waits for a pipe token before doing any work.

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::json;

use super::{Result, error, storage};

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::io;
    use std::mem::{size_of, zeroed};
    use std::os::windows::{ffi::OsStrExt, io::AsRawHandle};
    use std::path::Path;
    use std::process::Child;
    use std::ptr::{null, null_mut};

    type Handle = *mut c_void;
    const EXTENDED: i32 = 9;
    const JOB_MEMORY: u32 = 0x200;
    const KILL_ON_CLOSE: u32 = 0x2000;
    const ACTIVE_PROCESS: u32 = 8;

    #[repr(C)]
    struct BasicLimits {
        process_time: i64,
        job_time: i64,
        flags: u32,
        min_working_set: usize,
        max_working_set: usize,
        active_limit: u32,
        affinity: usize,
        priority: u32,
        scheduling: u32,
    }

    #[repr(C)]
    struct ExtendedLimits {
        basic: BasicLimits,
        io: [u64; 6],
        process_memory: usize,
        job_memory: usize,
        peak_process_memory: usize,
        peak_job_memory: usize,
    }

    #[repr(C)]
    struct MemoryStatus {
        length: u32,
        load: u32,
        total_physical: u64,
        available_physical: u64,
        commit_limit: u64,
        available_commit: u64,
        total_virtual: u64,
        available_virtual: u64,
        reserved: u64,
    }

    #[repr(C)]
    struct ProcessList {
        assigned: u32,
        listed: u32,
        ids: [usize; 7],
    }

    #[repr(C)]
    struct ProcessMemory {
        size: u32,
        faults: u32,
        peak_working_set: usize,
        working_set: usize,
        pool: [usize; 4],
        page: [usize; 2],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> Handle;
        fn SetInformationJobObject(job: Handle, class: i32, data: *const c_void, len: u32) -> i32;
        fn QueryInformationJobObject(job: Handle, class: i32, data: *mut c_void, len: u32, actual: *mut u32) -> i32;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn TerminateJobObject(job: Handle, exit_code: u32) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
        fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
        fn GetDiskFreeSpaceExW(path: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn K32GetProcessMemoryInfo(process: Handle, info: *mut ProcessMemory, len: u32) -> i32;
    }

    pub(super) const RESERVATION: usize = 2 * 1024 * 1024 * 1024;

    pub(super) struct Job(Handle);

    fn result(status: i32) -> io::Result<()> {
        if status == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }

    impl Job {
        pub(super) fn new() -> io::Result<Self> {
            let handle = unsafe { CreateJobObjectW(null(), null()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(handle);
            let mut limits: ExtendedLimits = unsafe { zeroed() };
            limits.basic.flags = JOB_MEMORY | KILL_ON_CLOSE | ACTIVE_PROCESS;
            limits.basic.active_limit = 7;
            limits.job_memory = RESERVATION;
            result(unsafe { SetInformationJobObject(handle, EXTENDED, (&raw const limits).cast(), size_of::<ExtendedLimits>() as u32) })?;
            Ok(job)
        }

        pub(super) fn assign(&self, child: &Child) -> io::Result<()> {
            result(unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle()) })
        }

        pub(super) fn terminate(&self) {
            unsafe { TerminateJobObject(self.0, 124) };
        }

        pub(super) fn peak_commit(&self) -> io::Result<usize> {
            let mut data: ExtendedLimits = unsafe { zeroed() };
            self.query(EXTENDED, &mut data)?;
            Ok(data.peak_job_memory)
        }

        pub(super) fn sample(&self) -> io::Result<(usize, usize)> {
            let mut list: ProcessList = unsafe { zeroed() };
            self.query(3, &mut list)?;
            let mut working_set = 0;
            for pid in &list.ids[..list.listed as usize] {
                let handle = unsafe { OpenProcess(0x1000, 0, *pid as u32) };
                if handle.is_null() {
                    continue;
                }
                let mut info: ProcessMemory = unsafe { zeroed() };
                let ok = unsafe { K32GetProcessMemoryInfo(handle, &mut info, size_of::<ProcessMemory>() as u32) };
                unsafe { CloseHandle(handle) };
                if ok != 0 {
                    working_set += info.working_set;
                }
            }
            Ok((list.assigned as usize, working_set))
        }

        fn query<T>(&self, class: i32, data: &mut T) -> io::Result<()> {
            result(unsafe { QueryInformationJobObject(self.0, class, (data as *mut T).cast(), size_of::<T>() as u32, null_mut()) })
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    pub(super) fn resources(root: &Path) -> io::Result<(u64, u64, u64)> {
        let mut memory: MemoryStatus = unsafe { zeroed() };
        memory.length = size_of::<MemoryStatus>() as u32;
        result(unsafe { GlobalMemoryStatusEx(&mut memory) })?;
        let path: Vec<_> = root.as_os_str().encode_wide().chain([0]).collect();
        let mut disk_free = 0;
        result(unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut disk_free, null_mut(), null_mut()) })?;
        Ok((memory.available_physical, memory.available_commit, disk_free))
    }
}

#[cfg(windows)]
pub(super) fn preflight(root: &Path, workers: usize) -> Result<serde_json::Value> {
    let (physical, commit, disk) = windows::resources(root)?;
    if disk < 20 * 1024 * 1024 * 1024 || commit < (workers * windows::RESERVATION) as u64 {
        return Err(error("RESOURCE_INTERRUPTED", format!("disk available {disk}, physical available {physical}, commit headroom {commit}")));
    }
    Ok(json!({"diskAvailableBytes": disk, "physicalAvailableBytes": physical, "commitHeadroomBytes": commit}))
}

#[cfg(windows)]
pub(super) fn run(command: &mut Command, log: &Path, limit: Duration) -> Result<()> {
    let started = Instant::now();
    let job = windows::Job::new()?;
    let stdout = File::options().write(true).create_new(true).open(log.join("stdout"))?;
    let stderr = File::options().write(true).create_new(true).open(log.join("stderr"))?;
    let mut child = command.stdin(Stdio::piped()).stdout(stdout).stderr(stderr).spawn()?;
    let pid = child.id();
    let attach = job.assign(&child).and_then(|()| child.stdin.take().expect("worker gate").write_all(b"go"));
    if let Err(err) = attach {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error("WORKER_JOB_SETUP", err.to_string()));
    }
    let mut sampled_count = 0;
    let mut sampled_working_set = 0;
    let mut samples = 0;
    let status = loop {
        if let Ok((count, working_set)) = job.sample() {
            sampled_count = sampled_count.max(count);
            sampled_working_set = sampled_working_set.max(working_set);
            samples += 1;
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() >= limit {
            job.terminate();
            let _ = child.wait();
            return Err(error("RESOURCE_INTERRUPTED", format!("worker {pid} reached its job deadline")));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let active = job.sample().map(|(count, _)| count)?;
    let peak_commit = job.peak_commit()?;
    storage::write_new(&log.join("job.json"), &serde_json::to_vec(&json!({
        "pid": pid, "exitCode": status.code(), "wallMs": started.elapsed().as_millis(),
        "enforcedJobCommitBytes": windows::RESERVATION, "enforcedActiveProcesses": 7,
        "peakJobCommitBytes": peak_commit, "sampledPeakWorkingSetBytes": sampled_working_set,
        "sampledPeakActiveProcesses": sampled_count, "samples": samples, "activeAtExit": active,
    }))?)?;
    if !status.success() || active != 0 {
        return Err(error("WORKER_EXIT", format!("worker {pid} exited with {status}; {active} active job members, see {}", log.display())));
    }
    Ok(())
}

#[cfg(not(windows))]
pub(super) fn preflight(_root: &Path, _workers: usize) -> Result<serde_json::Value> {
    Err(error("WORKER_JOB_SETUP", "native coordination requires Windows Job Objects"))
}

#[cfg(not(windows))]
pub(super) fn run(_command: &mut Command, _log: &Path, _limit: Duration) -> Result<()> {
    Err(error("WORKER_JOB_SETUP", "native coordination requires Windows Job Objects"))
}
