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
- Safe by design: v1 reads metadata only. It never moves, renames or
  deletes user files, and the index never leaves the laptop

Always skipped while scanning: Windows, Program Files, ProgramData,
AppData, `node_modules`, hidden tool folders (`.cache`, `.vscode`,
...), cache/temp folders, and code projects (detected by `.git`,
`package.json`, `composer.json`, `pyproject.toml`) unless enabled.

## Architecture

```text
React + TypeScript (Vite)          Rust (Tauri v2)
  sidebar / search / grid    --->    commands: get_stats, search_files,
  preview pane / settings            start_scan, get/update_settings,
        ^                            open_path, reveal_path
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
- **Duplicates view** from the original plan is not in this MVP;
  Large Files and Recent are.

## Roadmap

1. First Windows CI build green; test launch on the target laptop
2. Folder watcher + scheduled rescan, tray icon, Duplicates view
3. Content search (PDF/Word text, OCR), organise actions with
   preview and undo
4. Name/trademark check, code signing, auto-update, release
