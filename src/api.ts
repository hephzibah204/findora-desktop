import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface FileRecord {
  id: number;
  path: string;
  name: string;
  folder: string;
  extension: string;
  category: string;
  sizeBytes: number;
  modifiedAt: number;
  createdAt: number | null;
  favourite: boolean;
  tags: string[];
  note: string | null;
  contentSnippet: string | null;
  matchedInContent: boolean;
}

export interface CategoryStat {
  category: string;
  count: number;
  totalBytes: number;
}

export interface Stats {
  totalCount: number;
  totalBytes: number;
  categories: CategoryStat[];
  recentCount: number;
  largeCount: number;
  lastScanAt: number | null;
  scanning: boolean;
}

export interface AutoCleanupSettings {
  enabled: boolean;
  /** 0 = Sunday .. 6 = Saturday */
  weekday: number;
  hour: number;
  minute: number;
  categoryIds: string[];
}

export interface Settings {
  roots: string[];
  includeProjectFolders: boolean;
  watchFolders: boolean;
  closeToTray: boolean;
  contentIndexing: boolean;
  autoCleanup: AutoCleanupSettings;
  whatsappFolder: string | null;
}

export const DEFAULT_AUTO_CLEANUP: AutoCleanupSettings = {
  enabled: false,
  weekday: 0,
  hour: 10,
  minute: 0,
  categoryIds: [
    "user_temp",
    "windows_temp",
    "thumbnail_cache",
    "directx_shader_cache",
    "crash_dumps",
    "chrome_cache",
    "edge_cache",
    "firefox_cache",
  ],
};

export function defaultSettings(): Settings {
  return {
    roots: [],
    includeProjectFolders: false,
    watchFolders: true,
    closeToTray: false,
    contentIndexing: true,
    autoCleanup: { ...DEFAULT_AUTO_CLEANUP },
    whatsappFolder: null,
  };
}

export interface SearchResponse {
  items: FileRecord[];
  total: number;
}

export interface ScanProgress {
  phase: "scanning" | "done" | "error";
  currentRoot: string | null;
  filesSeen: number;
  filesIndexed: number;
  message: string | null;
}

export const isTauri =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

const EMPTY_STATS: Stats = {
  totalCount: 0,
  totalBytes: 0,
  categories: [],
  recentCount: 0,
  largeCount: 0,
  lastScanAt: null,
  scanning: false,
};

function requireTauri(action: string): void {
  if (!isTauri) {
    throw new Error(
      `${action} needs the Findora desktop app. This browser preview only shows the interface with an empty index.`,
    );
  }
}

export async function getStats(): Promise<Stats> {
  if (!isTauri) return EMPTY_STATS;
  return invoke<Stats>("get_stats");
}

export async function searchFiles(args: {
  query: string;
  category: string;
  sort: string;
  limit: number;
  offset: number;
  folderPath?: string | null;
}): Promise<SearchResponse> {
  if (!isTauri) return { items: [], total: 0 };
  return invoke<SearchResponse>("search_files", {
    folderPath: null,
    ...args,
  });
}

export async function startScan(): Promise<void> {
  requireTauri("Scanning");
  await invoke("start_scan");
}

export async function getSettings(): Promise<Settings> {
  if (!isTauri) return defaultSettings();
  return invoke<Settings>("get_settings");
}

export async function updateSettings(settings: Settings): Promise<Settings> {
  requireTauri("Saving settings");
  return invoke<Settings>("update_settings", { settings });
}

export async function openPath(path: string): Promise<void> {
  requireTauri("Opening files");
  await invoke("open_path", { path });
}

export async function revealPath(path: string): Promise<void> {
  requireTauri("Showing files in Explorer");
  await invoke("reveal_path", { path });
}

export function assetUrl(path: string): string {
  return isTauri ? convertFileSrc(path) : "";
}

export async function onScanProgress(
  handler: (progress: ScanProgress) => void,
): Promise<UnlistenFn | null> {
  if (!isTauri) return null;
  return listen<ScanProgress>("scan-progress", (event) => handler(event.payload));
}

export async function onFocusSearch(handler: () => void): Promise<UnlistenFn | null> {
  if (!isTauri) return null;
  return listen("focus-search", () => handler());
}

// ------------------------------------------------------------------
// PC Cleanup / optimizer
// ------------------------------------------------------------------

export interface DiskInfo {
  name: string;
  mountPoint: string;
  totalBytes: number;
  availableBytes: number;
  usedBytes: number;
  isRemovable: boolean;
}

export interface MemoryInfo {
  totalBytes: number;
  usedBytes: number;
  availableBytes: number;
  freeBytes: number;
  swapTotalBytes: number;
  swapUsedBytes: number;
}

export interface ProcessInfo {
  pid: number;
  name: string;
  memoryBytes: number;
  cpuPercent: number;
  protected: boolean;
}

export interface SystemOverview {
  disks: DiskInfo[];
  memory: MemoryInfo;
  processes: ProcessInfo[];
}

export interface JunkCategory {
  id: string;
  label: string;
  description: string;
  safetyNote: string;
  defaultSelected: boolean;
  reviewOnly: boolean;
  scanOnly: boolean;
  sizeBytes: number;
  fileCount: number;
  skippedCount: number;
  available: boolean;
  unavailableReason: string | null;
}

export interface JunkScanResult {
  categories: JunkCategory[];
  totalReclaimableBytes: number;
}

export interface CleanCategoryResult {
  id: string;
  label: string;
  freedBytes: number;
  deletedCount: number;
  skippedCount: number;
  skippedBytes: number;
  message: string | null;
}

export interface CleanResult {
  results: CleanCategoryResult[];
  totalFreedBytes: number;
}

export interface StartupApp {
  name: string;
  command: string;
  source: string;
  enabled: boolean;
  toggleable: boolean;
}

export interface DuplicateFile {
  path: string;
  name: string;
  sizeBytes: number;
  modifiedAt: number;
}

export interface DuplicateGroup {
  hash: string;
  sizeBytes: number;
  files: DuplicateFile[];
  reclaimableBytes: number;
}

export interface DuplicateScanResult {
  groups: DuplicateGroup[];
  candidatesTotal: number;
  filesHashed: number;
  bytesHashed: number;
  capped: boolean;
  capNote: string | null;
}

export interface DuplicateTrashGroup {
  hash: string;
  sizeBytes: number;
  allPaths: string[];
  selectedPaths: string[];
}

export interface TrashDuplicatesResult {
  trashedCount: number;
  freedBytes: number;
  failures: string[];
}

export async function getSystemOverview(): Promise<SystemOverview | null> {
  if (!isTauri) return null;
  return invoke<SystemOverview>("get_system_overview");
}

export async function endProcess(pid: number, name: string): Promise<string> {
  requireTauri("Ending processes");
  return invoke<string>("end_process", { pid, name });
}

export async function scanJunk(): Promise<JunkScanResult> {
  requireTauri("Junk scanning");
  return invoke<JunkScanResult>("scan_junk");
}

export async function cleanJunk(categoryIds: string[]): Promise<CleanResult> {
  requireTauri("Cleanup");
  return invoke<CleanResult>("clean_junk", { categoryIds });
}

export async function listStartupApps(): Promise<StartupApp[]> {
  if (!isTauri) return [];
  return invoke<StartupApp[]>("list_startup_apps");
}

export async function setStartupEnabled(
  name: string,
  enabled: boolean,
): Promise<StartupApp[]> {
  requireTauri("Changing startup apps");
  return invoke<StartupApp[]>("set_startup_enabled", { name, enabled });
}

export async function scanDuplicates(): Promise<DuplicateScanResult> {
  requireTauri("Duplicate scanning");
  return invoke<DuplicateScanResult>("scan_duplicates");
}

export async function trashDuplicates(
  groups: DuplicateTrashGroup[],
): Promise<TrashDuplicatesResult> {
  requireTauri("Moving duplicates to the Recycle Bin");
  return invoke<TrashDuplicatesResult>("trash_duplicates", { groups });
}

export async function openRecycleBin(): Promise<void> {
  requireTauri("Opening the Recycle Bin");
  await invoke("open_recycle_bin");
}

// ------------------------------------------------------------------
// Phase 2: watcher, content search, disk map, uninstaller
// ------------------------------------------------------------------

export interface WatcherStatus {
  enabled: boolean;
  watchingRoots: string[];
  lastEventAt: number | null;
  lastError: string | null;
}

export interface ContentProgress {
  phase: "indexing" | "done" | "error";
  processed: number;
  total: number;
  skipped: number;
  message: string | null;
}

export interface ContentStatus {
  indexing: boolean;
  enabled: boolean;
  indexedCount: number;
  pendingCount: number;
  message: string | null;
}

export interface FolderSize {
  path: string;
  name: string;
  totalBytes: number;
  fileCount: number;
}

export interface DiskMapData {
  root: string | null;
  totalBytes: number;
  fileCount: number;
  children: FolderSize[];
  largestFolders: FolderSize[];
  largestFiles: FileRecord[];
}

export interface InstalledProgram {
  id: string;
  name: string;
  publisher: string | null;
  version: string | null;
  sizeBytes: number | null;
  installDate: string | null;
  installLocation: string | null;
  isSystem: boolean;
  canUninstall: boolean;
  refuseReason: string | null;
}

export interface LeftoverFolder {
  path: string;
  sizeBytes: number;
  fileCount: number;
  location: string;
}

export interface TrashLeftoversResult {
  trashedCount: number;
  freedBytes: number;
  failures: string[];
}

export async function getWatcherStatus(): Promise<WatcherStatus> {
  if (!isTauri) {
    return { enabled: false, watchingRoots: [], lastEventAt: null, lastError: null };
  }
  return invoke<WatcherStatus>("get_watcher_status");
}

export async function getContentStatus(): Promise<ContentStatus> {
  if (!isTauri) {
    return { indexing: false, enabled: false, indexedCount: 0, pendingCount: 0, message: null };
  }
  return invoke<ContentStatus>("get_content_status");
}

export async function reindexContent(): Promise<void> {
  requireTauri("Content indexing");
  await invoke("reindex_content");
}

export async function diskMap(path: string | null): Promise<DiskMapData> {
  if (!isTauri) {
    return { root: path, totalBytes: 0, fileCount: 0, children: [], largestFolders: [], largestFiles: [] };
  }
  return invoke<DiskMapData>("disk_map", { path });
}

export async function listPrograms(): Promise<InstalledProgram[]> {
  if (!isTauri) return [];
  return invoke<InstalledProgram[]>("list_programs");
}

export async function uninstallProgram(id: string): Promise<string> {
  requireTauri("Uninstalling programs");
  return invoke<string>("uninstall_program", { id });
}

export async function scanLeftovers(program: InstalledProgram): Promise<LeftoverFolder[]> {
  requireTauri("Leftover scanning");
  return invoke<LeftoverFolder[]>("scan_leftovers", {
    name: program.name,
    publisher: program.publisher,
    installLocation: program.installLocation,
  });
}

export async function trashLeftovers(
  program: InstalledProgram,
  selectedPaths: string[],
): Promise<TrashLeftoversResult> {
  requireTauri("Moving leftovers to the Recycle Bin");
  return invoke<TrashLeftoversResult>("trash_leftovers", {
    name: program.name,
    publisher: program.publisher,
    installLocation: program.installLocation,
    selectedPaths,
  });
}

export async function onContentProgress(
  handler: (progress: ContentProgress) => void,
): Promise<UnlistenFn | null> {
  if (!isTauri) return null;
  return listen<ContentProgress>("content-progress", (event) => handler(event.payload));
}

export async function onIndexChanged(
  handler: (changed: number) => void,
): Promise<UnlistenFn | null> {
  if (!isTauri) return null;
  return listen<number>("index-changed", (event) => handler(event.payload));
}

export async function onNavigate(
  handler: (section: string) => void,
): Promise<UnlistenFn | null> {
  if (!isTauri) return null;
  return listen<string>("navigate", (event) => handler(event.payload));
}

export interface AutoCleanupEvent {
  freedBytes: number;
  skippedCount: number;
  message: string;
}

export async function onAutoCleanupDone(
  handler: (event: AutoCleanupEvent) => void,
): Promise<UnlistenFn | null> {
  if (!isTauri) return null;
  return listen<AutoCleanupEvent>("auto-cleanup-done", (event) => handler(event.payload));
}

// ------------------------------------------------------------------
// Phase 3: collections, tags, rename/organise, schedule, WhatsApp
// ------------------------------------------------------------------

export interface Collection {
  id: number | null;
  name: string;
  query: string;
  builtin: boolean;
  count: number;
}

export interface RenamePreviewItem {
  oldPath: string;
  oldName: string;
  newName: string;
  newPath: string;
  collision: boolean;
  error: string | null;
}

export interface OrganisePreviewItem {
  oldPath: string;
  name: string;
  newPath: string;
  category: string;
}

export interface MoveResult {
  movedCount: number;
  failures: string[];
  message: string;
}

export interface CleanupHistoryEntry {
  id: number;
  ranAt: number;
  trigger: string;
  categories: string[];
  freedBytes: number;
  skippedCount: number;
  detail: string;
}

export interface WhatsAppGroup {
  kind: string;
  label: string;
  count: number;
  totalBytes: number;
  items: FileRecord[];
}

export interface WhatsAppMedia {
  found: boolean;
  root: string | null;
  totalCount: number;
  totalBytes: number;
  groups: WhatsAppGroup[];
  capped: boolean;
  note: string;
}

export async function listCollections(): Promise<Collection[]> {
  if (!isTauri) return [];
  return invoke<Collection[]>("list_collections");
}

export async function createCollection(name: string, query: string): Promise<Collection[]> {
  requireTauri("Smart collections");
  return invoke<Collection[]>("create_collection", { name, query });
}

export async function updateCollection(
  id: number,
  name: string,
  query: string,
): Promise<Collection[]> {
  requireTauri("Smart collections");
  return invoke<Collection[]>("update_collection", { id, name, query });
}

export async function deleteCollection(id: number): Promise<Collection[]> {
  requireTauri("Smart collections");
  return invoke<Collection[]>("delete_collection", { id });
}

export async function setFavourite(path: string, favourite: boolean): Promise<void> {
  requireTauri("Favourites");
  await invoke("set_favourite", { path, favourite });
}

export async function addTag(path: string, tag: string): Promise<string[]> {
  requireTauri("Tags");
  return invoke<string[]>("add_tag", { path, tag });
}

export async function removeTag(path: string, tag: string): Promise<string[]> {
  requireTauri("Tags");
  return invoke<string[]>("remove_tag", { path, tag });
}

export async function setNote(path: string, note: string): Promise<void> {
  requireTauri("Notes");
  await invoke("set_note", { path, note });
}

export async function previewRename(args: {
  paths: string[];
  pattern: string;
  find: string;
  replace: string;
}): Promise<RenamePreviewItem[]> {
  requireTauri("Batch rename");
  return invoke<RenamePreviewItem[]>("preview_rename", args);
}

export async function applyRename(args: {
  paths: string[];
  pattern: string;
  find: string;
  replace: string;
}): Promise<MoveResult> {
  requireTauri("Batch rename");
  return invoke<MoveResult>("apply_rename", args);
}

export async function undoRename(): Promise<MoveResult> {
  requireTauri("Undo rename");
  return invoke<MoveResult>("undo_rename");
}

export async function previewOrganise(
  paths: string[],
  target: string,
): Promise<OrganisePreviewItem[]> {
  requireTauri("Organise");
  return invoke<OrganisePreviewItem[]>("preview_organise", { paths, target });
}

export async function applyOrganise(paths: string[], target: string): Promise<MoveResult> {
  requireTauri("Organise");
  return invoke<MoveResult>("apply_organise", { paths, target });
}

export async function undoOrganise(): Promise<MoveResult> {
  requireTauri("Undo organise");
  return invoke<MoveResult>("undo_organise");
}

export async function defaultOrganiseTarget(): Promise<string> {
  if (!isTauri) return "";
  return invoke<string>("default_organise_target");
}

export async function runScheduledCleanupNow(): Promise<CleanResult> {
  requireTauri("Scheduled cleanup");
  return invoke<CleanResult>("run_scheduled_cleanup_now");
}

export async function listCleanupHistory(): Promise<CleanupHistoryEntry[]> {
  if (!isTauri) return [];
  return invoke<CleanupHistoryEntry[]>("list_cleanup_history");
}

export async function whatsappMedia(): Promise<WhatsAppMedia> {
  if (!isTauri) {
    return {
      found: false,
      root: null,
      totalCount: 0,
      totalBytes: 0,
      groups: [],
      capped: false,
      note: "WhatsApp media detection runs in the desktop app.",
    };
  }
  return invoke<WhatsAppMedia>("whatsapp_media");
}
