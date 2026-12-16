//! Installed-program listing and uninstall (Phase 2).
//!
//! Safety model:
//! - Programs are read from the standard uninstall registry keys.
//! - Uninstall re-reads the registry entry in Rust by ID; the
//!   frontend never supplies a command. The registered command is
//!   parsed into (executable, args) and validated: it must resolve
//!   to an existing .exe, or msiexec with a product GUID. Scripts
//!   (.bat/.cmd/.ps1), rundll32 and unresolvable commands are
//!   refused with the reason shown. Nothing is ever executed as a
//!   shell string.
//! - System/Microsoft components are flagged, and the UI confirm
//!   names the program before anything runs. The uninstaller itself
//!   is interactive; Findora starts it and reports that honestly.
//! - Leftovers are only ever shown for review and moved to the
//!   Recycle Bin on explicit selection, after re-deriving the
//!   candidate set server-side.

use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledProgram {
    /// "HKCU|<subkey>" / "HKLM|<subkey>" / "HKLM32|<subkey>".
    pub id: String,
    pub name: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    pub size_bytes: Option<i64>,
    pub install_date: Option<String>,
    pub install_location: Option<String>,
    pub is_system: bool,
    pub can_uninstall: bool,
    pub refuse_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftoverFolder {
    pub path: String,
    pub size_bytes: u64,
    pub file_count: u64,
    /// AppData (local) | AppData (roaming) | ProgramData | Program Files
    pub location: String,
}

/// Split a command line into tokens, honouring double quotes.
/// Pure; unit-tested.
pub fn split_command_line(command: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut has_token = false;
    for ch in command.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                has_token = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if has_token {
                    tokens.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            c => {
                current.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        tokens.push(current);
    }
    tokens
}

fn is_guid(value: &str) -> bool {
    let trimmed = value.trim().trim_start_matches('{').trim_end_matches('}');
    let parts: Vec<&str> = trimmed.split('-').collect();
    parts.len() == 5
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_hexdigit()))
        && parts[0].len() == 8
        && parts[4].len() == 12
}

/// Parse and validate a registered uninstall command into
/// (executable, args). Pure apart from the existence check the
/// caller performs; unit-tested.
pub fn parse_uninstall_command(command: &str) -> Result<(String, Vec<String>), String> {
    let command = command.trim();
    if command.is_empty() {
        return Err("No uninstall command is registered for this program.".to_string());
    }
    // Expand the environment variables Windows commonly embeds.
    let expanded = expand_env_vars(command);

    let (exe, args) = if let Some(rest) = expanded.strip_prefix('"') {
        let end = rest
            .find('"')
            .ok_or_else(|| "Uninstall command has an unbalanced quote.".to_string())?;
        let exe = rest[..end].to_string();
        let args = split_command_line(&rest[end + 1..]);
        (exe, args)
    } else {
        // Unquoted: the executable ends at the first .exe boundary.
        let lower = expanded.to_lowercase();
        if let Some(pos) = lower.find(".exe") {
            let exe = expanded[..pos + 4].to_string();
            let args = split_command_line(&expanded[pos + 4..]);
            (exe, args)
        } else {
            let tokens = split_command_line(&expanded);
            let Some((first, rest)) = tokens.split_first() else {
                return Err("Uninstall command is empty.".to_string());
            };
            (first.clone(), rest.to_vec())
        }
    };

    let exe_name = Path::new(&exe)
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let exe_lower = exe.to_lowercase();

    if exe_lower.ends_with(".bat")
        || exe_lower.ends_with(".cmd")
        || exe_lower.ends_with(".ps1")
        || exe_lower.ends_with(".vbs")
        || exe_lower.ends_with(".js")
    {
        return Err(
            "The registered uninstaller is a script, which Findora will not run.".to_string(),
        );
    }
    if [
        "rundll32.exe",
        "rundll32",
        "powershell.exe",
        "pwsh.exe",
        "cmd.exe",
        "wscript.exe",
        "cscript.exe",
        "mshta.exe",
    ]
    .contains(&exe_name.as_str())
    {
        return Err(
            "The registered uninstaller runs through a shell or script host, which Findora will not run. Uninstall it from Windows Settings instead."
                .to_string(),
        );
    }
    if exe_name == "msiexec.exe" || exe_name == "msiexec" {
        // Require a product GUID with /X (or /I, converted to /X).
        let mut guid: Option<String> = None;
        let mut kept_args: Vec<String> = Vec::new();
        for arg in &args {
            let lower = arg.to_lowercase();
            if let Some(rest) = lower.strip_prefix("/x").or_else(|| lower.strip_prefix("/i")) {
                let candidate = if rest.is_empty() {
                    None
                } else {
                    Some(arg[2..].to_string())
                };
                if let Some(candidate) = candidate {
                    if is_guid(&candidate) {
                        guid = Some(candidate);
                        continue;
                    }
                }
                // Bare /X or /I: the next token may be the GUID;
                // handled by the GUID check below.
                continue;
            }
            if is_guid(arg) && guid.is_none() {
                guid = Some(arg.clone());
                continue;
            }
            kept_args.push(arg.clone());
        }
        let guid = guid.ok_or_else(|| {
            "The Windows Installer command has no product code Findora can verify."
                .to_string()
        })?;
        let mut final_args = vec!["/X".to_string(), guid];
        final_args.extend(kept_args);
        let system_root = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let msiexec = system_root.join("System32").join("msiexec.exe");
        return Ok((msiexec.to_string_lossy().to_string(), final_args));
    }
    if !exe_lower.ends_with(".exe") {
        return Err(format!(
            "The registered uninstaller ({exe}) is not an executable Findora can verify."
        ));
    }
    Ok((exe, args))
}

fn expand_env_vars(command: &str) -> String {
    let mut out = String::with_capacity(command.len());
    let mut rest = command;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let Some(end_rel) = rest[start + 1..].find('%') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let name = &rest[start + 1..start + 1 + end_rel];
        match std::env::var_os(name) {
            Some(value) => out.push_str(&value.to_string_lossy()),
            None => {
                out.push('%');
                out.push_str(name);
                out.push('%');
            }
        }
        rest = &rest[start + 1 + end_rel + 1..];
    }
    out.push_str(rest);
    out
}

/// Validate a parsed command against the disk: the executable must
/// exist. Returns the refusal reason when it must not run.
pub fn validate_uninstall_executable(exe: &str) -> Result<(), String> {
    if Path::new(exe).is_file() {
        Ok(())
    } else {
        Err(format!(
            "The registered uninstaller no longer exists: {exe}. The program may already be removed; Windows Settings can clear the entry."
        ))
    }
}

fn format_install_date(raw: &str) -> Option<String> {
    // Registry InstallDate is usually YYYYMMDD.
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() == 8 {
        Some(format!(
            "{}-{}-{}",
            &digits[0..4],
            &digits[4..6],
            &digits[6..8]
        ))
    } else if raw.trim().is_empty() {
        None
    } else {
        Some(raw.trim().to_string())
    }
}

#[cfg(windows)]
mod windows_programs {
    use super::{format_install_date, parse_uninstall_command, validate_uninstall_executable};
    use super::InstalledProgram;
    use winreg::enums::*;
    use winreg::RegKey;

    pub const UNINSTALL_KEY: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    pub const UNINSTALL_KEY_32: &str =
        r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";

    fn hive_for(id_prefix: &str) -> Option<(RegKey, &'static str)> {
        match id_prefix {
            "HKCU" => Some((RegKey::predef(HKEY_CURRENT_USER), UNINSTALL_KEY)),
            "HKLM" => Some((RegKey::predef(HKEY_LOCAL_MACHINE), UNINSTALL_KEY)),
            "HKLM32" => Some((RegKey::predef(HKEY_LOCAL_MACHINE), UNINSTALL_KEY_32)),
            _ => None,
        }
    }

    fn read_entry(hive: &RegKey, key_path: &str, subkey: &str, prefix: &str) -> Option<InstalledProgram> {
        let key = hive.open_subkey(format!(r"{key_path}\{subkey}")).ok()?;
        let name: String = key.get_value("DisplayName").ok()?;
        if name.trim().is_empty() {
            return None;
        }
        let publisher: Option<String> = key.get_value("Publisher").ok();
        let version: Option<String> = key.get_value("DisplayVersion").ok();
        let install_location: Option<String> = key.get_value("InstallLocation").ok();
        let install_date = key
            .get_value::<String, _>("InstallDate")
            .ok()
            .and_then(|raw| format_install_date(&raw));
        let size_bytes = key
            .get_value::<u32, _>("EstimatedSize")
            .ok()
            .map(|kb| kb as i64 * 1024);
        let system_component: u32 = key.get_value("SystemComponent").unwrap_or(0);
        let parent_key: Option<String> = key.get_value("ParentKeyName").ok();
        let is_microsoft = publisher
            .as_deref()
            .map(|p| p.to_lowercase().contains("microsoft"))
            .unwrap_or(false);
        let is_system = system_component == 1 || parent_key.is_some() || is_microsoft;

        let command: Option<String> = key
            .get_value::<String, _>("QuietUninstallString")
            .ok()
            .filter(|c| !c.trim().is_empty())
            .or_else(|| key.get_value::<String, _>("UninstallString").ok());
        let (can_uninstall, refuse_reason) = match &command {
            None => (
                false,
                Some("No uninstall command is registered.".to_string()),
            ),
            Some(command) => match parse_uninstall_command(command) {
                Ok((exe, _args)) => match validate_uninstall_executable(&exe) {
                    Ok(()) => (true, None),
                    Err(reason) => (false, Some(reason)),
                },
                Err(reason) => (false, Some(reason)),
            },
        };

        Some(InstalledProgram {
            id: format!("{prefix}|{subkey}"),
            name,
            publisher,
            version,
            size_bytes,
            install_date,
            install_location: install_location.filter(|l| !l.trim().is_empty()),
            is_system,
            can_uninstall,
            refuse_reason,
        })
    }

    pub fn list() -> Vec<InstalledProgram> {
        let mut programs = Vec::new();
        for (prefix, hive, key_path) in [
            ("HKCU", RegKey::predef(HKEY_CURRENT_USER), UNINSTALL_KEY),
            ("HKLM", RegKey::predef(HKEY_LOCAL_MACHINE), UNINSTALL_KEY),
            ("HKLM32", RegKey::predef(HKEY_LOCAL_MACHINE), UNINSTALL_KEY_32),
        ] {
            let Ok(key) = hive.open_subkey(key_path) else {
                continue;
            };
            for subkey in key.enum_keys().flatten() {
                if let Some(program) = read_entry(&hive, key_path, &subkey, prefix) {
                    programs.push(program);
                }
            }
        }
        programs.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        programs
    }

    /// Re-read one entry's command from the registry by ID. The
    /// frontend's copy of the data is never trusted for execution.
    pub fn command_for(id: &str) -> Result<(String, String), String> {
        let (prefix, subkey) = id
            .split_once('|')
            .ok_or_else(|| "Invalid program identifier.".to_string())?;
        if subkey.contains('\\') || subkey.contains('/') {
            return Err("Invalid program identifier.".to_string());
        }
        let (hive, key_path) =
            hive_for(prefix).ok_or_else(|| "Invalid program identifier.".to_string())?;
        let key = hive
            .open_subkey(format!(r"{key_path}\{subkey}"))
            .map_err(|_| "That program is no longer registered. Refresh the list.".to_string())?;
        let name: String = key
            .get_value("DisplayName")
            .map_err(|_| "That program entry has no name.".to_string())?;
        let command: String = key
            .get_value::<String, _>("QuietUninstallString")
            .ok()
            .filter(|c| !c.trim().is_empty())
            .or_else(|| key.get_value::<String, _>("UninstallString").ok())
            .ok_or_else(|| "No uninstall command is registered for this program.".to_string())?;
        Ok((name, command))
    }
}

pub fn list_programs() -> Vec<InstalledProgram> {
    #[cfg(windows)]
    {
        windows_programs::list()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Start the registered uninstaller after re-reading and validating
/// it. The uninstaller is interactive, so this returns once it has
/// started; completion is the user's to confirm in its own window.
pub fn uninstall_program(id: &str) -> Result<String, String> {
    #[cfg(windows)]
    {
        let (name, command) = windows_programs::command_for(id)?;
        let (exe, args) = parse_uninstall_command(&command)?;
        validate_uninstall_executable(&exe)?;
        std::process::Command::new(&exe)
            .args(&args)
            .spawn()
            .map_err(|e| format!("Could not start the uninstaller for {name}: {e}"))?;
        Ok(format!(
            "The uninstaller for {name} has started. Follow its prompts, then refresh this list. Afterwards, Findora can scan for leftover folders."
        ))
    }
    #[cfg(not(windows))]
    {
        let _ = id;
        Err("Uninstalling programs is Windows-only.".to_string())
    }
}

// ------------------------------------------------------------------
// Leftovers
// ------------------------------------------------------------------

fn leftover_roots() -> Vec<(PathBuf, &'static str)> {
    let mut roots = Vec::new();
    if let Some(local) = dirs::data_local_dir() {
        roots.push((local, "AppData (local)"));
    }
    if let Some(roaming) = dirs::data_dir() {
        roots.push((roaming, "AppData (roaming)"));
    }
    let program_data = std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    roots.push((program_data, "ProgramData"));
    if let Some(program_files) = std::env::var_os("ProgramFiles").map(PathBuf::from) {
        roots.push((program_files, "Program Files"));
    }
    roots
}

/// Normalised match keys from a program name/publisher: lowercase
/// alphanumeric tokens of 3+ chars, plus the full squashed name.
fn match_keys(name: &str, publisher: Option<&str>) -> Vec<String> {
    let mut keys = Vec::new();
    for source in [Some(name), publisher].into_iter().flatten() {
        let squashed: String = source
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_lowercase();
        if squashed.len() >= 4 {
            keys.push(squashed);
        }
        for token in source.split(|c: char| !c.is_ascii_alphanumeric()) {
            let token = token.to_lowercase();
            if token.len() >= 4 && !["the", "for", "windows", "microsoft"].contains(&token.as_str())
            {
                keys.push(token);
            }
        }
    }
    keys.sort();
    keys.dedup();
    keys
}

fn folder_stats(path: &Path) -> (u64, u64) {
    let mut size = 0u64;
    let mut count = 0u64;
    for entry in walkdir::WalkDir::new(path).follow_links(false).into_iter().flatten() {
        if entry.file_type().is_file() {
            if let Ok(metadata) = entry.metadata() {
                size += metadata.len();
                count += 1;
            }
        }
    }
    (size, count)
}

/// Candidate leftover folders: direct children of AppData /
/// ProgramData / Program Files whose name matches the program, plus
/// the registered install location if it still exists. Review-only.
pub fn scan_leftovers(
    name: &str,
    publisher: Option<&str>,
    install_location: Option<&str>,
) -> Vec<LeftoverFolder> {
    let keys = match_keys(name, publisher);
    let mut leftovers = Vec::new();
    let mut seen: Vec<String> = Vec::new();

    if let Some(location) = install_location {
        let path = PathBuf::from(location.trim().trim_matches('"'));
        if path.is_dir() {
            let (size_bytes, file_count) = folder_stats(&path);
            seen.push(path.to_string_lossy().to_lowercase());
            leftovers.push(LeftoverFolder {
                path: path.to_string_lossy().to_string(),
                size_bytes,
                file_count,
                location: "Install folder".to_string(),
            });
        }
    }

    for (root, label) in leftover_roots() {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let folder_name = entry.file_name().to_string_lossy().to_lowercase();
            let squashed: String = folder_name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect();
            let matches = keys
                .iter()
                .any(|key| squashed == *key || squashed.starts_with(key.as_str()));
            if !matches {
                continue;
            }
            let path_text = path.to_string_lossy().to_string();
            if seen.contains(&path_text.to_lowercase()) {
                continue;
            }
            seen.push(path_text.to_lowercase());
            let (size_bytes, file_count) = folder_stats(&path);
            leftovers.push(LeftoverFolder {
                path: path_text,
                size_bytes,
                file_count,
                location: label.to_string(),
            });
        }
    }
    leftovers.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    leftovers
}

/// Move explicitly selected leftover folders to the Recycle Bin.
/// The candidate set is re-derived here; only folders that are
/// still candidates can be trashed, whatever the frontend sends.
pub fn trash_leftovers(
    name: &str,
    publisher: Option<&str>,
    install_location: Option<&str>,
    selected_paths: &[String],
) -> Result<(u64, u64, Vec<String>), String> {
    let candidates = scan_leftovers(name, publisher, install_location);
    let candidate_paths: Vec<String> = candidates
        .iter()
        .map(|c| c.path.to_lowercase())
        .collect();
    let mut trashed = 0u64;
    let mut freed = 0u64;
    let mut failures = Vec::new();
    for selected in selected_paths {
        let Some(candidate) = candidates
            .iter()
            .find(|c| c.path.eq_ignore_ascii_case(selected))
        else {
            failures.push(format!(
                "Not a leftover candidate for {name}, left alone: {selected}"
            ));
            continue;
        };
        if !candidate_paths.contains(&selected.to_lowercase()) {
            continue;
        }
        match trash::delete(&candidate.path) {
            Ok(()) => {
                trashed += 1;
                freed += candidate.size_bytes;
            }
            Err(error) => failures.push(format!(
                "Could not move to Recycle Bin: {} ({error})",
                candidate.path
            )),
        }
    }
    Ok((trashed, freed, failures))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_exe_with_args_parses() {
        let (exe, args) = parse_uninstall_command(
            r#""C:\Program Files\Acme App\unins000.exe" /SILENT /NORESTART"#,
        )
        .unwrap();
        assert_eq!(exe, r"C:\Program Files\Acme App\unins000.exe");
        assert_eq!(args, vec!["/SILENT", "/NORESTART"]);
    }

    #[test]
    fn unquoted_exe_with_spaces_parses() {
        let (exe, args) =
            parse_uninstall_command(r"C:\Program Files\Acme\uninstall.exe /S").unwrap();
        assert_eq!(exe, r"C:\Program Files\Acme\uninstall.exe");
        assert_eq!(args, vec!["/S"]);
    }

    #[test]
    #[cfg(windows)]
    fn msiexec_guid_required_and_normalised() {
        let (exe, args) = parse_uninstall_command(
            r"MsiExec.exe /I{12345678-1234-1234-1234-1234567890AB}",
        )
        .unwrap();
        assert!(exe.to_lowercase().ends_with(r"system32\msiexec.exe"));
        assert_eq!(args[0], "/X");
        assert_eq!(args[1], "{12345678-1234-1234-1234-1234567890AB}");
        assert!(parse_uninstall_command("MsiExec.exe /X").is_err());
        assert!(parse_uninstall_command("MsiExec.exe /quiet").is_err());
    }

    #[test]
    fn scripts_and_rundll_refused() {
        assert!(parse_uninstall_command(r"C:\Temp\remove.bat").is_err());
        assert!(parse_uninstall_command(r"powershell.exe -File C:\x.ps1").is_err());
        assert!(parse_uninstall_command(r"cmd.exe /c del /q C:\x").is_err());
        assert!(parse_uninstall_command(
            r"rundll32.exe C:\Windows\System32\setupapi.dll,InstallHinfSection"
        )
        .is_err());
        assert!(parse_uninstall_command("").is_err());
        assert!(parse_uninstall_command(r"C:\Tools\helper.dll").is_err());
    }

    #[test]
    fn command_line_splitting() {
        assert_eq!(
            split_command_line(r#"/S "C:\My Folder\log.txt" /quiet"#),
            vec!["/S", r"C:\My Folder\log.txt", "/quiet"]
        );
    }
}
