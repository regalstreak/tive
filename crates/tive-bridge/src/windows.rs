//! What Windows does not say by itself about other programs: their environment and the folder they
//! are in, as they lie in the memory of each. Only of programs of the same user, and of 64 bits as
//! we are. Of all others there is nothing, and that is no failure.

use std::ffi::c_void;

use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, TCP_TABLE_OWNER_PID_CONNECTIONS};
use windows_sys::Win32::Networking::WinSock::AF_INET;
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_BASIC_INFORMATION, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ, QueryFullProcessImageNameW,
};

/// Where things lie in a process of 64 bits. They have not moved since Windows Vista, and what is
/// read elsewhere makes no sense and is dropped.
const PARAMETERS: usize = 0x20;
const FOLDER: usize = 0x38;
const ENVIRONMENT: usize = 0x80;
const ENVIRONMENT_SIZE: usize = 0x3f0;
/// More than Windows lets anyone have.
const MOST: usize = 4 << 20;

/// Closed when it goes.
struct Program(HANDLE);

impl Drop for Program {
    fn drop(&mut self) {
        // SAFETY: It was opened by us, and is closed once.
        unsafe { CloseHandle(self.0) };
    }
}

impl Program {
    fn open(pid: u32) -> Option<Self> {
        // SAFETY: A plain call; it answers null for what may not be opened.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid) };
        (!handle.is_null()).then_some(Self(handle))
    }

    fn read(&self, at: usize, size: usize) -> Option<Vec<u8>> {
        let mut bytes = vec![0u8; size];
        let mut got = 0;
        // SAFETY: It writes no more than `size` into `bytes`, and fails for what is not there.
        let is_read =
            unsafe { ReadProcessMemory(self.0, at as *const c_void, bytes.as_mut_ptr().cast(), size, &mut got) };
        (is_read != 0 && got == size).then_some(bytes)
    }

    fn number(&self, at: usize) -> Option<usize> {
        self.read(at, 8).and_then(|bytes| Some(u64::from_le_bytes(bytes.try_into().ok()?) as usize))
    }

    /// Where its parameters are.
    fn parameters(&self) -> Option<usize> {
        if !cfg!(target_pointer_width = "64") {
            return None;
        }
        // SAFETY: All zeros is a valid one, and it is as large as is said.
        let mut basic: PROCESS_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<PROCESS_BASIC_INFORMATION>() as u32;
        let into = std::ptr::from_mut(&mut basic).cast();
        // SAFETY: As above.
        let status =
            unsafe { NtQueryInformationProcess(self.0, ProcessBasicInformation, into, size, std::ptr::null_mut()) };
        let block = basic.PebBaseAddress as usize;
        (status == 0 && block != 0).then(|| self.number(block + PARAMETERS)).flatten().filter(|at| *at != 0)
    }

    fn words(&self, at: usize, size: usize) -> Option<Vec<u16>> {
        let bytes = self.read(at, size.min(MOST) & !1)?;
        Some(bytes.chunks_exact(2).map(|two| u16::from_le_bytes([two[0], two[1]])).collect())
    }

    fn environment(&self) -> Option<Vec<String>> {
        let parameters = self.parameters()?;
        let (at, size) = (self.number(parameters + ENVIRONMENT)?, self.number(parameters + ENVIRONMENT_SIZE)?);
        let words = self.words(at, size)?;
        let all = words.split(|word| *word == 0).take_while(|one| !one.is_empty());
        Some(all.map(String::from_utf16_lossy).collect())
    }

    fn folder(&self) -> Option<String> {
        let parameters = self.parameters()?;
        let size = self.read(parameters + FOLDER, 2)?;
        let size = usize::from(u16::from_le_bytes([size[0], size[1]]));
        let folder = String::from_utf16_lossy(&self.words(self.number(parameters + FOLDER + 8)?, size)?);
        // Always with a `\` at its end, which only a disk keeps.
        let short = folder.trim_end_matches('\\');
        Some(if short.ends_with(':') { folder } else { short.to_owned() }).filter(|folder| !folder.is_empty())
    }

    /// What it has in memory, in bytes.
    fn memory(&self) -> u64 {
        // SAFETY: As above.
        let mut counters: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        counters.cb = size;
        // SAFETY: As above.
        let is_known = unsafe { K32GetProcessMemoryInfo(self.0, &mut counters, size) };
        if is_known == 0 { 0 } else { counters.WorkingSetSize as u64 }
    }
}

pub fn environment(pid: u32) -> Option<Vec<String>> {
    Program::open(pid)?.environment()
}

pub fn folder(pid: u32) -> Option<String> {
    Program::open(pid)?.folder()
}

/// Every program that we may look into: its environment, and how much memory it has.
pub fn programs() -> Vec<(Vec<String>, u64)> {
    let looked = pids().into_iter().filter_map(|pid| {
        let program = Program::open(pid)?;
        Some((program.environment()?, program.memory()))
    });
    looked.collect()
}

fn pids() -> Vec<u32> {
    parents().into_iter().map(|(pid, ..)| pid).collect()
}

/// Every program: its number, that of the one that started it, and its name.
pub fn parents() -> Vec<(u32, u32, String)> {
    let mut all = Vec::new();
    // SAFETY: A list as of now, which is ours to close.
    let list = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if list == INVALID_HANDLE_VALUE {
        return all;
    }
    let list = Program(list);
    // SAFETY: All zeros is a valid one, once it says how large it is.
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    // SAFETY: Both write into `entry` alone.
    let mut is_there = unsafe { Process32FirstW(list.0, &mut entry) } != 0;
    while is_there {
        let name = entry.szExeFile.split(|letter| *letter == 0).next().unwrap_or_default();
        all.push((entry.th32ProcessID, entry.th32ParentProcessID, String::from_utf16_lossy(name)));
        // SAFETY: As above.
        is_there = unsafe { Process32NextW(list.0, &mut entry) } != 0;
    }
    all
}

/// What we start from now on does not get our own pipes. Whoever reads from them would otherwise wait
/// until that ends as well, and not only we.
pub fn keep_pipes() {
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: both take any handle, also none, and only change whether it is passed on.
        unsafe { SetHandleInformation(GetStdHandle(which), HANDLE_FLAG_INHERIT, 0) };
    }
}

/// The file it was started from.
pub fn program(pid: u32) -> Option<std::path::PathBuf> {
    let program = Program::open(pid)?;
    let mut path = vec![0u16; 32 * 1024];
    let mut size = path.len() as u32;
    // SAFETY: It writes no more than `size` into `path`, and says how much that was.
    let is_read = unsafe { QueryFullProcessImageNameW(program.0, 0, path.as_mut_ptr(), &mut size) };
    (is_read != 0).then(|| String::from_utf16_lossy(&path[..size as usize]).into())
}

/// Whose a connection within this computer is, by both of its ports.
pub fn connected(from: u16, to: u16) -> Vec<u32> {
    let mut size = 0u32;
    let (family, class) = (u32::from(AF_INET), TCP_TABLE_OWNER_PID_CONNECTIONS);
    // SAFETY: Without room for it, it only says how much it needs.
    unsafe { GetExtendedTcpTable(std::ptr::null_mut(), &mut size, 0, family, class, 0) };
    // Numbers, so that it lies where numbers may; and some more, as others connect meanwhile.
    let mut table = vec![0u32; size as usize / 4 + 1024];
    size = (table.len() * 4) as u32;
    // SAFETY: It writes no more than `size` into `table`.
    if unsafe { GetExtendedTcpTable(table.as_mut_ptr().cast(), &mut size, 0, family, class, 0) } != 0 {
        return Vec::new();
    }
    // How many, and then six numbers for each: state, address and port here and there, and whose.
    let rows = table[1..].chunks_exact(6).take(table[0] as usize);
    let port = |number: u32| u16::from_be(number as u16);
    rows.filter(|row| port(row[2]) == from && port(row[4]) == to).map(|row| row[5]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_and_the_folder_of_another_program_are_known() {
        let folder_of = std::env::temp_dir();
        let mut other = std::process::Command::new("ping")
            .args(["-n", "20", "127.0.0.1"])
            .env("TIVE_TERMINAL", "t-of-the-test")
            .current_dir(&folder_of)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        let (said, at) = (environment(other.id()), folder(other.id()));
        let mark = "TIVE_TERMINAL=t-of-the-test".to_owned();
        let ours = programs().into_iter().find(|(environment, _)| environment.contains(&mark));
        other.kill().unwrap();
        other.wait().unwrap();
        assert!(said.unwrap().contains(&mark));
        assert_eq!(at.unwrap().to_lowercase(), folder_of.to_string_lossy().trim_end_matches('\\').to_lowercase());
        assert!(ours.unwrap().1 > 100_000);
    }
}
