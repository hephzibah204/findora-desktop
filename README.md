# Findora (working name)

Every file on your laptop, one place. Findora indexes your main
folders once, then lets you see and search **all videos, all
documents and all pictures in one place**, instantly, without moving
a single file.

> **Name status:** "Findora" is a working title. No trademark or
> domain clearance has been done; that check is owed before any
> public release. The bundle identifier `ng.findora.desktop` is a
> placeholder for the same reason.

## What it does

- One-place library: All Files, Videos, Documents, Pictures, Audio,
  Archives, Installers, Recent, Large Files, with counts and sizes
- Instant search from a local SQLite index (FTS5), with filter syntax
  `type:video`, `ext:pdf`, `size:>500mb`, `date:2026`,
  `folder:Downloads`, plus clickable filter chips
- Preview pane: pictures, playable video/audio and PDFs preview in
  place through Tauri's asset protocol; metadata for everything
- Open, Show in Explorer, Copy path; keyboard-first
  (Ctrl+K search, arrows move, Enter opens)
- Ctrl+Alt+F from any app summons Findora and focuses search
- Settings for scan folders; code-project folders are excluded by
  default, with a toggle to include them
- Safe by design: the library reads metadata only and the index
  never leaves the laptop. Deletion exists only in PC Cleanup,
  under the safety model below

## PC Cleanup & Optimizer

A CCleaner-style cleanup view, without the dark patterns:

- **Disks**: every drive with total/used/free and a usage bar
- **Junk scan**: user temp, Windows temp, thumbnail cache, DirectX
  shader cache, crash dumps & error reports, Chrome/Edge/Firefox
  caches, Recycle Bin (scan-only, emptied in Explorer) and old
  installers in Downloads (90+ days, review-only, unchecked by
  default). Each category shows size, file count, what it is and a
  safety note. Cleaning asks for confirmation listing the selected
  categories, then reports freed bytes and skipped/locked files per
  category
- **Memory**: total/used/available RAM and swap, top 15 processes
  by memory with CPU %, and End process behind a confirm that names
  the process. There is deliberately **no RAM booster button**:
  Windows manages its memory cache, high usage with plenty
  available is healthy, and Findora claims no speed percentages.
  Real gains come from closing heavy apps and trimming startup apps
- **Startup apps**: HKCU Run entries can be toggled off/on; the
  original registry value is backed up to app-data JSON first and
  restored exactly. HKLM entries are listed read-only (they need
  administrator rights)
- **Duplicates**: same-size files over 1 MB from the index are
  blake3-hashed (capped at 500 files / 2 GB, cap reported honestly)
  to prove identical content. Selected copies move to the Recycle
  Bin, never permanent deletion, and at least one copy per group
  must remain

### Cleanup safety model

- Deletion only touches an allowlist of known temp/cache roots
  derived in Rust from category IDs. The frontend never sends
  arbitrary paths for deletion, and unknown category IDs are refused
- Every file is validated to stay under its category root (lexical
  and canonical checks); symlinks/junctions are never followed, the
  root itself is never deleted, empty subfolders only are removed,
  and locked files are skipped and counted, never forced
- Temp files younger than 24 hours are left alone (they may belong
  to a running installer). Windows-temp files needing admin rights
  are skipped and reported, not escalated
- User files are never auto-selected. Old installers and duplicates
  go to the Recycle Bin. Temp/cache deletion is permanent and the
  confirm modal says so plainly
- Ending a process is refused in Rust for protected Windows
  processes (System, Registry, smss, csrss, wininit, winlogon,
  services, lsass, svchost, dwm, explorer, Memory Compression),
  Findora itself and PIDs 0-4, and the live process name is
  re-checked so a reused PID cannot end the wrong app
- Duplicate trashing re-hashes every copy in the group and checks
  the index before moving anything, so stale UI data cannot trash
  a file that is not a proven duplicate

Always skipped while scanning: Windows, Program Files, ProgramData,
AppData, `node_modules`, hidden tool folders (`.cache`, `.vscode`,
...), cache/temp folders, and code projects (detected by `.git`,
`package.json`, `composer.json`, `pyproject.toml`) unless enabled.

## Architecture

```text
React + TypeScript (Vite)          Rust (Tauri v2)
  sidebar / search / grid    --->    commands: get_stats, search_files,
  preview pane / settings            start_scan, get/update_settings,
  PC Cleanup view                    open_path, reveal_path,
        ^                            get_system_overview, end_process,
        |  scan-progress events      scan/clean_junk, startup apps,
        +--------------------------  duplicates (scan/trash)
        |  scan-progress events
        +--------------------------  parallel walker (rayon across
                                     roots, walkdir pruning)
                                     SQLite index (rusqlite, WAL,
                                     FTS5 over name/path) in the
                                     app data directory
```

- Default scan roots are the OS main folders (Desktop, Downloads,
  Documents, Pictures, Videos, Music) resolved through known-folder
  APIs, so a OneDrive-backed Desktop is found correctly.
- Rescans are incremental: seen files are upserted in batches and
  index rows under scanned roots that no longer exist are removed.
- Open/reveal are restricted to paths already in the index.
- Asset-protocol scope allows `$HOME` (denying AppData, node_modules
  and `.git`); user-added roots outside home are allowed at runtime.

## Build

### Windows installer via CI (recommended)

Push to GitHub and run the **Windows build** workflow
(`.github/workflows/windows-build.yml`), or trigger it manually with
*Run workflow*. It typechecks and builds the frontend, runs the Rust
unit tests, builds with tauri-action on `windows-latest`, and uploads
the unsigned NSIS installer as a workflow artifact. No secrets are
required. The installer uses the WebView2 download bootstrapper
(the Tauri default), so it stays small on machines that already have
WebView2.

### Local Windows build

Prerequisites: Node 24, Rust stable (MSVC toolchain) and the
Microsoft C++ Build Tools. Then:

```powershell
npm ci
npm run tauri build -- --bundles nsis
```

The installer lands in
`src-tauri\target\release\bundle\nsis\`.

### Frontend-only preview (any OS)

```bash
npm ci
npm run dev
```

Open the Vite URL. The interface renders with an honestly empty
index and a banner explaining that scanning/search need the desktop
app. There is no sample-data mode.

### Development with the desktop shell

```bash
npm run tauri dev
```

## Known limitations

- **Not yet compiled or run on Windows.** The frontend typechecks
  and builds; the Rust backend still needs its first `cargo test` /
  Windows build in CI, then a test launch on a real laptop
  (including Device Guard / SmartScreen behaviour).
- **Unsigned installer.** Windows SmartScreen will warn until code
  signing is set up in the release phase.
- **No folder watcher yet.** The index refreshes on manual rescan;
  live watching and scheduled rescans are Phase 2, as is the system
  tray icon (marked TODO in `src-tauri/Cargo.toml`).
- **No content search yet.** Names and paths only; PDF/Word text and
  OCR are Phase 3.
- **OneDrive placeholders** are indexed by metadata; previewing a
  cloud-only file may download it. Labelling cloud-only files is
  still owed.
- **Recycle Bin emptying** is scan-only: Findora shows its size and
  opens it in Explorer rather than calling the shell empty-bin API
  unverified. Emptying from Findora can come once that API path is
  verified on Windows.
- **Cleanup/RAM/startup/duplicates are not yet run on Windows.**
  The frontend typechecks and builds; the Rust (sysinfo, winreg,
  trash, blake3) needs its first CI compile and a careful test on a
  real laptop, starting with scan-only checks before any clean.

## Roadmap

1. First Windows CI build green; test launch on the target laptop
2. Folder watcher + scheduled rescan, tray icon
3. Content search (PDF/Word text, OCR), organise actions with
   preview and undo
4. Name/trademark check, code signing, auto-update, release
