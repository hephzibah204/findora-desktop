# Findora (working name)

Every file on your laptop, one place. Findora indexes your main
folders once, then lets you see and search **all videos, all
documents and all pictures in one place**, instantly, without moving
a single file.

> **Name status:** "Findora" is a working title. No trademark or
> domain clearance has been done; that check is owed before any
> public release. The bundle identifier `ng.findora.desktop` is a
> placeholder for the same reason.
>
> **Proprietary software.** Copyright Abiodun Emmanuel Gbadamosi /
> Hephzibah Holdings. All rights reserved. No permission is granted
> to copy, modify, distribute or use this source code. See
> `LICENSE`.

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

## Phase 2: live index, content search, disk map, uninstaller

- **Folder watcher** (notify, debounced): scan roots are watched
  live; creates, edits, renames and deletes update the SQLite index
  incrementally and the UI refreshes itself. Pauses during a full
  scan, respects the same exclusions and project-folder setting,
  and reports watcher errors in Settings. Toggle in Settings,
  default on
- **System tray**: Open Findora / Scan now / PC Cleanup / Quit,
  left-click shows the window. Close-to-tray is a Settings toggle,
  default off (close quits unless turned on). Ctrl+Alt+F still
  summons Findora from any app
- **Content search**: text is extracted locally from PDF, DOCX,
  XLSX, PPTX, TXT/MD/CSV/LOG and common code files (25 MB per-file
  cap, stored text capped, encrypted/corrupt files skipped) into a
  separate FTS5 table. Plain searches match names and content;
  `content:term` searches content only. Results show a snippet with
  a "matched in content" label. Indexing runs in the background
  with progress and never blocks name search. Toggle in Settings,
  default on. Extracted text never leaves the laptop
- **Disk Map**: treemap of indexed folder sizes with drill-in and
  breadcrumb, drive overview, largest folders and files; clicking
  a folder filters the library to it. It reflects scanned folders,
  not the whole drive, and says so
- **Installed Programs**: HKCU/HKLM/WOW6432Node uninstall entries
  with publisher, version, size, install date and location;
  search/sort; system/Microsoft components flagged. Uninstall runs
  only after a confirm naming the program, and the registered
  command is parsed and validated in Rust (quoted executable or
  `msiexec /X {guid}`; scripts and shell hosts refused; the
  executable must exist) — never shell-string execution. Leftover
  folders in AppData/ProgramData/Program Files are shown for
  review and move to the Recycle Bin only on explicit selection

## Phase 3: collections, tags, rename, organise, schedule, WhatsApp

- **Smart collections**: built-ins (Large PDFs, Recent downloads,
  Videos this year, Old installers, Favourites) plus user saved
  searches with full CRUD in the sidebar, each with a live count
- **Tags, favourites, notes**: stored in SQLite keyed by path,
  edited from the preview pane, shown on result cards, searchable
  with `tag:name` and `fav:yes`. They survive rescans and Findora
  renames/moves, and are pruned when a file leaves the index
- **Batch rename**: tick files, pattern with `{name}`, `{n}`,
  `{nn}`, `{date}`, `{folder}`, `{ext}` plus find/replace, live
  preview table, collisions block apply, confirm before renaming,
  undo the last batch from a manifest in app data. Indexed files
  only, never system paths
- **Organise into folders**: preview plan by category and
  year/month into a chosen target (default `Documents\Organised`),
  collision-safe `(2)` naming, confirm, move with manifest, undo
  the last organise. Nothing moves without preview + confirm
- **Scheduled auto-cleanup**: weekly day/time and junk categories
  in Settings, runs while Findora is running (window or tray),
  only allowlisted temp/cache categories — never old installers,
  duplicates or user files, enforced in Rust whatever the settings
  contain. Every run is recorded in the Cleanup history report
- **WhatsApp Media**: detects WhatsApp Desktop media locations, or
  a folder you pick (for example a phone backup), and groups
  pictures, videos, audio and documents with dates and sizes.
  Read-only; honest empty state when nothing is found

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

- **Phase 2 + 3 are not yet compiled or run on Windows.** The MVP
  and PC Cleanup builds are CI-green with a built NSIS installer;
  the watcher, tray, content search, disk map, uninstaller,
  collections, tags, rename/organise, scheduled cleanup and
  WhatsApp view still need their first CI compile, then a careful
  test launch on a real laptop.
- **Unsigned installer.** SmartScreen warns, and strict
  Application Control / Device Guard policies can block unsigned
  executables outright. An OV code-signing certificate is planned;
  Findora stays proprietary, so no open-source signing route.
- **Content extraction caps.** Files over 25 MB, encrypted or
  corrupt documents, and scanned-image PDFs (no OCR) are skipped
  and counted. Office text extraction reads the XML parts directly,
  so exotic formatting can produce rougher text.
- **Watcher granularity.** Single-file changes index content
  immediately; documents inside a brand-new folder get their text
  on the next content pass. Tags/favourites/notes follow Findora
  renames; a rename done in Explorer is seen as delete + create, so
  its tags are pruned.
- **Leftover matching is heuristic.** Folders whose names match the
  program or publisher are candidates for review only, moved to the
  Recycle Bin on explicit selection, never auto-deleted. Program
  Files leftovers may need administrator rights and will report
  failures honestly.
- **WhatsApp detection** covers the common Desktop locations and a
  picked folder; Store-app media layout varies, so a copied phone
  Media folder is the reliable route.
- **Scheduled cleanup** runs only while Findora is running (window
  or tray); it does not install a Windows scheduled task.
- **OneDrive placeholders** are indexed by metadata; previewing a
  cloud-only file may download it. Labelling cloud-only files is
  still owed.
- **Recycle Bin emptying** is scan-only: Findora shows its size and
  opens it in Explorer rather than calling the shell empty-bin API
  unverified.

## Roadmap

1. Phase 2 + 3 CI build green; test launch on the target laptop
2. Name/trademark check, OV code signing, auto-update, release
3. OCR for scanned PDFs, cloud-only file labelling
