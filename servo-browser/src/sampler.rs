//! Opt-in CPU sampler for finding engine hot spots without admin rights.
//!
//! `ZRO_SAMPLE=<file>` starts a thread that, about once a millisecond,
//! suspends each thread whose name contains `ZRO_SAMPLE_THREADS` (default
//! "Script"), reads its registers, walks its call stack and resumes it.
//!
//! The walk uses each module's own unwind tables (`.pdata`), read once
//! before sampling, and `RtlVirtualUnwind`, which takes no locks. Nothing is
//! allocated while a thread is suspended, so a sampled thread holding the heap
//! or loader lock cannot deadlock the sampler. The walk stops at the first
//! address outside a known module (JIT code has no unwind tables).
//!
//! After `ZRO_SAMPLE_SECS` seconds (default 8) it writes the executable's
//! load address, the module ranges, then `count<TAB>thread<TAB>stack` lines,
//! the stack innermost first as comma separated addresses. A linker map
//! (`ZRO_LINK_MAP=1` at build time, see build.rs) turns addresses into
//! function names: `node bench/symbolize.mjs <samples> <map>`.

use std::collections::HashMap;
use std::io::Write;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, LocalFree};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, GetThreadContext, IMAGE_RUNTIME_FUNCTION_ENTRY, RtlVirtualUnwind, UNW_FLAG_NHANDLER,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
    TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, GetCurrentThreadId, GetThreadDescription, OpenThread, ResumeThread,
    SuspendThread, THREAD_GET_CONTEXT, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME,
};

/// CONTEXT_AMD64 | CONTEXT_CONTROL | CONTEXT_INTEGER | CONTEXT_FLOATING_POINT:
/// the registers the unwinder restores.
const CONTEXT_FULL: u32 = 0x0010_000B;
/// Deepest stack recorded, innermost frames first.
const MAX_DEPTH: usize = 96;
/// Frames kept in memory (8 bytes each), about 64 MB.
const FRAME_CAPACITY: usize = 8_000_000;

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

/// Windows fails with ERROR_NOACCESS for a context not aligned to 16 bytes,
/// which `CONTEXT` itself does not ask for.
#[repr(C, align(16))]
struct AlignedContext(CONTEXT);

struct Target {
    handle: HANDLE,
    name: String,
}

/// A loaded image and its unwind table, sorted by start address.
struct Module {
    base: u64,
    end: u64,
    name: String,
    functions: &'static [IMAGE_RUNTIME_FUNCTION_ENTRY],
}

impl Module {
    fn function(&self, rva: u32) -> Option<&IMAGE_RUNTIME_FUNCTION_ENTRY> {
        let index = self
            .functions
            .partition_point(|f| f.BeginAddress <= rva)
            .checked_sub(1)?;
        let function = &self.functions[index];
        (rva < function.EndAddress).then_some(function)
    }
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

/// The loaded modules with their `.pdata` tables, sorted by base address.
/// Modules stay loaded while the sampler reads them: the shell never
/// unloads a DLL, and a module unloaded by Windows is only skipped later.
fn modules() -> Vec<Module> {
    let mut modules = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return modules;
        }
        let mut entry: MODULEENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<MODULEENTRY32W>() as u32;
        let mut more = Module32FirstW(snapshot, &mut entry) != 0;
        while more {
            let base = entry.modBaseAddr as u64;
            let len = entry.szModule.iter().position(|&c| c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&entry.szModule[..len]);
            // PE32+: e_lfanew at 0x3C; the optional header follows the 4 byte
            // signature and 20 byte file header; the exception directory is
            // data directory 3, at offset 112 + 3 * 8 of the optional header.
            let nt = base + *((base + 0x3C) as *const u32) as u64;
            let optional = nt + 24;
            let (rva, size) = (
                *((optional + 136) as *const u32),
                *((optional + 140) as *const u32),
            );
            let count = size as usize / std::mem::size_of::<IMAGE_RUNTIME_FUNCTION_ENTRY>();
            let functions: &'static [IMAGE_RUNTIME_FUNCTION_ENTRY] = if rva == 0 || count == 0 {
                &[]
            } else {
                std::slice::from_raw_parts((base + rva as u64) as *const _, count)
            };
            modules.push(Module {
                base,
                end: base + entry.modBaseSize as u64,
                name,
                functions,
            });
            more = Module32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    modules.sort_by_key(|m| m.base);
    modules
}

fn module_at(modules: &[Module], address: u64) -> Option<&Module> {
    let index = modules
        .partition_point(|m| m.base <= address)
        .checked_sub(1)?;
    let module = &modules[index];
    (address < module.end).then_some(module)
}

/// The top of the committed stack region holding `rsp`.
fn stack_top(rsp: u64) -> u64 {
    unsafe {
        let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
        if VirtualQuery(
            rsp as *const _,
            &mut info,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        ) == 0
        {
            return rsp;
        }
        info.BaseAddress as u64 + info.RegionSize as u64
    }
}

/// Walks the suspended thread's stack from `context` into `frames`.
/// Allocation free: `frames` has room for MAX_DEPTH more entries.
fn walk(context: &mut CONTEXT, modules: &[Module], frames: &mut Vec<u64>) {
    let start = frames.len();
    let top = stack_top(context.Rsp);
    frames.push(context.Rip);
    while frames.len() - start < MAX_DEPTH {
        let pc = context.Rip;
        let rsp = context.Rsp;
        // A return address can point just past its call's function.
        let lookup = if frames.len() - start == 1 { pc } else { pc - 1 };
        let Some(module) = module_at(modules, lookup) else {
            break;
        };
        match module.function((lookup - module.base) as u32) {
            Some(function) => unsafe {
                let mut handler_data = std::ptr::null_mut();
                let mut establisher = 0;
                RtlVirtualUnwind(
                    UNW_FLAG_NHANDLER,
                    module.base,
                    pc,
                    function,
                    context,
                    &mut handler_data,
                    &mut establisher,
                    std::ptr::null_mut(),
                );
            },
            // A leaf function without unwind data: its return address is at
            // the top of the stack. Only possible for the innermost frame.
            None if frames.len() - start == 1 && rsp + 8 <= top => unsafe {
                context.Rip = *(rsp as *const u64);
                context.Rsp = rsp + 8;
            },
            None => break,
        }
        if context.Rip == 0 || context.Rsp <= rsp || context.Rsp >= top {
            break;
        }
        frames.push(context.Rip);
    }
}

fn run(path: std::path::PathBuf, filter: &str, duration: Duration) {
    let mut targets = HashMap::new();
    let mut modules = modules();
    let mut frames: Vec<u64> = Vec::with_capacity(FRAME_CAPACITY);
    // (thread, first frame, frame count, milliseconds since the start)
    let mut samples: Vec<(u32, u32, u16, u32)> = Vec::with_capacity(FRAME_CAPACITY / 8);
    let start = Instant::now();
    let mut refreshed = start - Duration::from_secs(1);
    let mut modules_refreshed = start;
    while start.elapsed() < duration &&
        frames.len() + 64 * MAX_DEPTH < frames.capacity() &&
        samples.len() + 64 < samples.capacity()
    {
        if refreshed.elapsed() > Duration::from_millis(200) {
            refresh(&mut targets, filter);
            refreshed = Instant::now();
        }
        if modules_refreshed.elapsed() > Duration::from_secs(1) {
            modules = self::modules();
            modules_refreshed = Instant::now();
        }
        for (&tid, target) in &targets {
            unsafe {
                if SuspendThread(target.handle) == u32::MAX {
                    continue;
                }
                let mut aligned: AlignedContext = std::mem::zeroed();
                let context = &mut aligned.0;
                context.ContextFlags = CONTEXT_FULL;
                let first = frames.len();
                if GetThreadContext(target.handle, context) != 0 {
                    walk(context, &modules, &mut frames);
                }
                ResumeThread(target.handle);
                if frames.len() > first {
                    let ms = start.elapsed().as_millis() as u32;
                    samples.push((tid, first as u32, (frames.len() - first) as u16, ms));
                }
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    // `ZRO_SAMPLE_TIMELINE=1` writes each sample by itself, in order, with its
    // time in a fourth column.
    let timeline = std::env::var_os("ZRO_SAMPLE_TIMELINE").is_some();
    let mut counts: HashMap<(u32, &[u64]), u32> = HashMap::new();
    for &(tid, first, len, _) in samples.iter().filter(|_| !timeline) {
        let stack = &frames[first as usize..first as usize + len as usize];
        *counts.entry((tid, stack)).or_default() += 1;
    }
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_by(|a, b| b.1.cmp(&a.1));
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as u64;
    let Ok(file) = std::fs::File::create(&path) else {
        return;
    };
    let mut file = std::io::BufWriter::new(file);
    let _ = writeln!(file, "base\t{base:#x}");
    for module in &modules {
        let _ = writeln!(
            file,
            "module\t{}\t{:#x}\t{:#x}",
            module.name,
            module.base,
            module.end - module.base
        );
    }
    for ((tid, stack), count) in counts {
        let name = targets.get(&tid).map_or("", |t| t.name.as_str());
        let stack: Vec<String> = stack.iter().map(|a| format!("{a:#x}")).collect();
        let _ = writeln!(file, "{count}\t{name}\t{}", stack.join(","));
    }
    for &(tid, first, len, ms) in samples.iter().filter(|_| timeline) {
        let stack = &frames[first as usize..first as usize + len as usize];
        let name = targets.get(&tid).map_or("", |t| t.name.as_str());
        let stack: Vec<String> = stack.iter().map(|a| format!("{a:#x}")).collect();
        let _ = writeln!(file, "1\t{name}\t{}\t{ms}", stack.join(","));
    }
    for target in targets.values() {
        unsafe { CloseHandle(target.handle) };
    }
}
