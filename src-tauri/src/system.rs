//! System overview (disks, RAM, processes) and startup apps.
//!
//! Honesty rules:
//! - No "RAM booster". Windows manages its memory cache; a high
//!   "used" figure with plenty available is normal and healthy.
//!   Real gains come from closing heavy apps and trimming startup
//!   apps, which is what this module exposes. No speed percentages
//!   are claimed anywhere.
//! - Ending a process requires the UI confirm (naming the process)
//!   and is refused here for protected Windows processes, Findora
//!   itself, and low PIDs, whatever the frontend sends.
//! - Startup toggles only touch HKCU Run entries, with the original
//!   registry value backed up to app-data JSON first so re-enabling
//!   restores it exactly. HKLM entries are listed read-only.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskInfo {
    pub name: String,
    pub mount_point: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub used_bytes: u64,
    pub is_removable: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryInfo {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub free_bytes: u64,
    pub swap_total_bytes: u64,
    pub swap_used_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub memory_bytes: u64,
    pub cpu_percent: f32,
    pub protected: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemOverview {
    pub disks: Vec<DiskInfo>,
    pub memory: MemoryInfo,
    pub processes: Vec<ProcessInfo>,
}

const PROTECTED_NAMES: [&str; 13] = [
    "system",
    "registry",
    "smss",
    "csrss",
    "wininit",
    "winlogon",
    "services",
    "lsass",
    "svchost",
    "dwm",
    "explorer",
    "memory compression",
    "system idle process",
];

fn normalize_process_name(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    lower
        .strip_suffix(".exe")
        .map(|s| s.to_string())
        .unwrap_or(lower)
}

/// Pure protection check, enforced in Rust regardless of the UI.
pub fn is_protected_process(pid: u32, name: &str, own_pid: u32) -> bool {
    if pid <= 4 || pid == own_pid {
        return true;
    }
    PROTECTED_NAMES.contains(&normalize_process_name(name).as_str())
}

pub fn system_overview() -> SystemOverview {
    let own_pid = std::process::id();

    let disks = sysinfo::Disks::new_with_refreshed_list()
        .list()
        .iter()
        .map(|disk| {
            let total = disk.total_space();
            let available = disk.available_space();
            DiskInfo {
                name: disk.name().to_string_lossy().to_string(),
                mount_point: disk.mount_point().to_string_lossy().to_string(),
                total_bytes: total,
                available_bytes: available,
                used_bytes: total.saturating_sub(available),
                is_removable: disk.is_removable(),
            }
        })
        .collect();

    let mut system = sysinfo::System::new();
    system.refresh_memory();
    // CPU percentages need two samples a short interval apart.
    system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
    system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);

    let memory = MemoryInfo {
        total_bytes: system.total_memory(),
        used_bytes: system.used_memory(),
        available_bytes: system.available_memory(),
        free_bytes: system.free_memory(),
        swap_total_bytes: system.total_swap(),
        swap_used_bytes: system.used_swap(),
    };

    let mut processes: Vec<ProcessInfo> = system
        .processes()
        .values()
        .map(|process| {
            let pid = process.pid().as_u32();
            let name = process.name().to_string_lossy().to_string();
            ProcessInfo {
                pid,
                protected: is_protected_process(pid, &name, own_pid),
                name,
                memory_bytes: process.memory(),
                cpu_percent: process.cpu_usage(),
            }
        })
        .collect();
    processes.sort_by(|a, b| b.memory_bytes.cmp(&a.memory_bytes));
    processes.truncate(15);

    SystemOverview {
        disks,
        memory,
        processes,
    }
}

/// End a process after the UI confirm. The expected name is
/// re-checked against the live process so a reused PID cannot end
/// the wrong program.
pub fn end_process(pid: u32, expected_name: &str) -> Result<String, String> {
    let own_pid = std::process::id();
    if is_protected_process(pid, expected_name, own_pid) {
        return Err(format!(
            "{expected_name} is a protected Windows process and cannot be ended from Findora."
        ));
    }
    let mut system = sysinfo::System::new();
    system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    let process = system
        .process(sysinfo::Pid::from(pid as usize))
        .ok_or_else(|| format!("Process {pid} is no longer running."))?;
    let live_name = process.name().to_string_lossy().to_string();
    if normalize_process_name(&live_name) != normalize_process_name(expected_name) {
        return Err(format!(
            "Process {pid} is now {live_name}, not {expected_name}. Refresh the list and try again."
        ));
    }
    if is_protected_process(pid, &live_name, own_pid) {
        return Err(format!(
            "{live_name} is a protected Windows process and cannot be ended from Findora."
        ));
    }
    if process.kill() {
        Ok(format!(
            "End signal sent to {live_name} (PID {pid}). Unsaved work in that app may be lost."
        ))
    } else {
        Err(format!(
            "Windows refused to end {live_name} (PID {pid}). It may be running with higher privileges."
        ))
    }
}

// ------------------------------------------------------------------
// Startup apps
// ------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupApp {
    pub name: String,
    pub command: String,
    /// "HKCU" (toggleable) or "HKLM" / "HKLM (32-bit)" (read-only).
    pub source: String,
    pub enabled: bool,
    pub toggleable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StartupBackupEntry {
    command: String,
    /// Registry value type, e.g. "REG_SZ" / "REG_EXPAND_SZ".
    vtype: String,
    /// Raw value bytes, restored exactly on re-enable.
    bytes: Vec<u8>,
}

type StartupBackup = std::collections::BTreeMap<String, StartupBackupEntry>;

fn backup_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("startup-backup.json")
}

fn load_backup(app_data_dir: &Path) -> StartupBackup {
    std::fs::read_to_string(backup_path(app_data_dir))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_backup(app_data_dir: &Path, backup: &StartupBackup) -> Result<(), String> {
    std::fs::create_dir_all(app_data_dir).map_err(|e| e.to_string())?;
    let raw = serde_json::to_string_pretty(backup).map_err(|e| e.to_string())?;
    std::fs::write(backup_path(app_data_dir), raw).map_err(|e| e.to_string())
}

#[cfg(windows)]
mod windows_startup {
    use super::{load_backup, save_backup, StartupApp, StartupBackupEntry};
    use std::path::Path;
    use winreg::enums::*;
    use winreg::{RegKey, RegValue};

    pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_KEY_32: &str =
        r"Software\Wow6432Node\Microsoft\Windows\CurrentVersion\Run";

    fn read_run(hive: RegKey, key_path: &str) -> Vec<(String, String)> {
        let Ok(key) = hive.open_subkey(key_path) else {
            return Vec::new();
        };
        let mut entries = Vec::new();
        for item in key.enum_values() {
            let Ok((name, _value)) = item else { continue };
            if name.is_empty() {
                continue;
            }
            let command = key
                .get_value::<String, _>(&name)
                .unwrap_or_else(|_| "(unreadable value)".to_string());
            entries.push((name, command));
        }
        entries
    }

    pub fn list(app_data_dir: &Path) -> Vec<StartupApp> {
        let mut apps = Vec::new();
        for (name, command) in read_run(RegKey::predef(HKEY_CURRENT_USER), RUN_KEY) {
            apps.push(StartupApp {
                name,
                command,
                source: "HKCU".to_string(),
                enabled: true,
                toggleable: true,
            });
        }
        // Disabled-by-Findora entries live in the backup file.
        for (name, entry) in load_backup(app_data_dir) {
            if !apps.iter().any(|a| a.source == "HKCU" && a.name == name) {
                apps.push(StartupApp {
                    name,
                    command: entry.command,
                    source: "HKCU".to_string(),
                    enabled: false,
                    toggleable: true,
                });
            }
        }
        for (name, command) in read_run(RegKey::predef(HKEY_LOCAL_MACHINE), RUN_KEY) {
            apps.push(StartupApp {
                name,
                command,
                source: "HKLM".to_string(),
                enabled: true,
                toggleable: false,
            });
        }
        for (name, command) in read_run(RegKey::predef(HKEY_LOCAL_MACHINE), RUN_KEY_32) {
            apps.push(StartupApp {
                name,
                command,
                source: "HKLM (32-bit)".to_string(),
                enabled: true,
                toggleable: false,
            });
        }
        apps.sort_by(|a, b| {
            a.source
                .cmp(&b.source)
                .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        apps
    }

    fn parse_reg_type(vtype: &str) -> RegType {
        match vtype {
            "REG_EXPAND_SZ" => REG_EXPAND_SZ,
            "REG_MULTI_SZ" => REG_MULTI_SZ,
            "REG_DWORD" => REG_DWORD,
            "REG_QWORD" => REG_QWORD,
            "REG_BINARY" => REG_BINARY,
            _ => REG_SZ,
        }
    }

    pub fn set_enabled(
        app_data_dir: &Path,
        name: &str,
        enabled: bool,
    ) -> Result<Vec<StartupApp>, String> {
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(RUN_KEY, KEY_READ | KEY_WRITE)
            .map_err(|e| format!("Could not open the HKCU Run key: {e}"))?;
        let mut backup = load_backup(app_data_dir);

        if enabled {
            let entry = backup.get(name).cloned().ok_or_else(|| {
                format!("No Findora backup found for {name}; it cannot be restored from here.")
            })?;
            if key.get_raw_value(name).is_ok() {
                return Err(format!("{name} is already enabled."));
            }
            let value = RegValue {
                bytes: entry.bytes.clone().into(),
                vtype: parse_reg_type(&entry.vtype),
            };
            key.set_raw_value(name, &value)
                .map_err(|e| format!("Could not restore {name}: {e}"))?;
            backup.remove(name);
            save_backup(app_data_dir, &backup)?;
        } else {
            let raw = key
                .get_raw_value(name)
                .map_err(|_| format!("{name} is not an enabled HKCU startup entry."))?;
            let command = key
                .get_value::<String, _>(name)
                .unwrap_or_else(|_| "(unreadable value)".to_string());
            // Back up the exact original value BEFORE deleting it.
            backup.insert(
                name.to_string(),
                StartupBackupEntry {
                    command,
                    vtype: format!("{:?}", raw.vtype),
                    bytes: raw.bytes.to_vec(),
                },
            );
            save_backup(app_data_dir, &backup)?;
            if let Err(error) = key.delete_value(name) {
                // Roll the backup back so state stays truthful.
                backup.remove(name);
                let _ = save_backup(app_data_dir, &backup);
                return Err(format!("Could not disable {name}: {error}"));
            }
        }
        Ok(list(app_data_dir))
    }
}

pub fn list_startup_apps(app_data_dir: &Path) -> Vec<StartupApp> {
    #[cfg(windows)]
    {
        windows_startup::list(app_data_dir)
    }
    #[cfg(not(windows))]
    {
        let _ = app_data_dir;
        Vec::new()
    }
}

pub fn set_startup_enabled(
    app_data_dir: &Path,
    name: &str,
    enabled: bool,
) -> Result<Vec<StartupApp>, String> {
    #[cfg(windows)]
    {
        windows_startup::set_enabled(app_data_dir, name, enabled)
    }
    #[cfg(not(windows))]
    {
        let _ = (app_data_dir, name, enabled);
        Err("Startup app toggles are Windows-only.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_processes_refused() {
        assert!(is_protected_process(0, "System Idle Process", 9999));
        assert!(is_protected_process(4, "System", 9999));
        assert!(is_protected_process(1234, "svchost.exe", 9999));
        assert!(is_protected_process(1234, "Explorer.EXE", 9999));
        assert!(is_protected_process(1234, "Memory Compression", 9999));
        assert!(is_protected_process(9999, "findora.exe", 9999));
        assert!(!is_protected_process(1234, "chrome.exe", 9999));
        assert!(!is_protected_process(1234, "Code.exe", 9999));
    }
}
