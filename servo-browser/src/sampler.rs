//! Opt-in CPU sampler for finding engine hot spots without admin rights.
//!
//! `ZRO_SAMPLE=<file>` starts a thread that, about once a millisecond,
//! suspends each thread whose name contains `ZRO_SAMPLE_THREADS` (default
//! "Script"), reads its instruction pointer and resumes it. Nothing is
//! allocated while a thread is suspended, so a sampled thread holding the
//! heap lock cannot deadlock the sampler. After `ZRO_SAMPLE_SECS` seconds
//! (default 8) it writes `count<TAB>thread<TAB>address` lines, most frequent
//! first, with the executable's load address on the first line. A linker map
//! (`ZRO_LINK_MAP=1` at build time, see build.rs) turns addresses into
//! function names: `node bench/symbolize.mjs <samples> <map>`.

use std::collections::HashMap;
use std::io::Write;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, LocalFree};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, GetThreadContext};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW, GetModuleHandleW,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, GetCurrentThreadId, GetThreadDescription, OpenThread, ResumeThread,
    SuspendThread, THREAD_GET_CONTEXT, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME,
};

/// CONTEXT_AMD64 | CONTEXT_CONTROL: enough for the instruction pointer.
const CONTEXT_CONTROL: u32 = 0x0010_0001;

pub fn start() {
    let Some(path) = std::env::var_os("ZRO_SAMPLE") else {
        return;
    };
    let filter = std::env::var("ZRO_SAMPLE_THREADS").unwrap_or_else(|_| "Script".into());
    let secs = std::env::var("ZRO_SAMPLE_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8);
    let _ = std::thread::Builder::new()
        .name("zro-sampler".into())
        .spawn(move || run(path.into(), &filter, Duration::from_secs(secs)));
}

struct Target {
    handle: HANDLE,
    name: String,
}

fn thread_name(handle: HANDLE) -> String {
    unsafe {
        let mut text = std::ptr::null_mut();
        if GetThreadDescription(handle, &mut text) < 0 || text.is_null() {
            return String::new();
        }
        let mut len = 0;
        while *text.add(len) != 0 {
            len += 1;
        }
        let name = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        name
    }
}

/// Opens the process's threads whose name contains `filter`.
fn refresh(targets: &mut HashMap<u32, Target>, filter: &str) {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return;
        }
        let pid = GetCurrentProcessId();
        let me = GetCurrentThreadId();
        let mut entry: THREADENTRY32 = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
        let mut more = Thread32First(snapshot, &mut entry) != 0;
        while more {
            let tid = entry.th32ThreadID;
            if entry.th32OwnerProcessID == pid && tid != me && !targets.contains_key(&tid) {
                let handle = OpenThread(
                    THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_LIMITED_INFORMATION,
                    0,
                    tid,
                );
                if !handle.is_null() {
                    let name = thread_name(handle);
                    if name.contains(filter) {
                        targets.insert(tid, Target { handle, name });
                    } else {
                        CloseHandle(handle);
                    }
                }
            }
            more = Thread32Next(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
}

/// The file name of the DLL holding `address`, empty for the executable,
/// "?" for memory outside any module (JIT code).
fn module_of(address: u64, exe: u64) -> String {
    unsafe {
        let mut module = std::ptr::null_mut();
        let flags =
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        if GetModuleHandleExW(flags, address as *const u16, &mut module) == 0 {
            return "?".into();
        }
        if module as u64 == exe {
            return String::new();
        }
        let mut buffer = [0u16; 260];
        let len = GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32) as usize;
        let path = String::from_utf16_lossy(&buffer[..len]);
        path.rsplit('\\').next().unwrap_or_default().to_string()
    }
}

fn run(path: std::path::PathBuf, filter: &str, duration: Duration) {
    let mut targets = HashMap::new();
    let mut samples: Vec<(u32, u64)> = Vec::with_capacity(2_000_000);
    let start = Instant::now();
    let mut refreshed = start - Duration::from_secs(1);
    while start.elapsed() < duration && samples.len() + 1024 < samples.capacity() {
        if refreshed.elapsed() > Duration::from_millis(200) {
            refresh(&mut targets, filter);
            refreshed = Instant::now();
        }
        for (&tid, target) in &targets {
            unsafe {
                if SuspendThread(target.handle) == u32::MAX {
                    continue;
                }
                let mut context: CONTEXT = std::mem::zeroed();
                context.ContextFlags = CONTEXT_CONTROL;
                let ok = GetThreadContext(target.handle, &mut context) != 0;
                ResumeThread(target.handle);
                if ok {
                    samples.push((tid, context.Rip));
                }
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let mut counts: HashMap<(u32, u64), u32> = HashMap::new();
    for sample in samples {
        *counts.entry(sample).or_default() += 1;
    }
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_by(|a, b| b.1.cmp(&a.1));
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as u64;
    let Ok(mut file) = std::fs::File::create(&path) else {
        return;
    };
    let _ = writeln!(file, "base\t{base:#x}");
    for ((tid, rip), count) in counts {
        let name = targets.get(&tid).map_or("", |t| t.name.as_str());
        let module = module_of(rip, base);
        let _ = writeln!(file, "{count}\t{name}\t{rip:#x}\t{module}");
    }
    for target in targets.values() {
        unsafe { CloseHandle(target.handle) };
    }
}
