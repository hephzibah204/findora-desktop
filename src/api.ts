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

export interface Settings {
  roots: string[];
  includeProjectFolders: boolean;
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
}): Promise<SearchResponse> {
  if (!isTauri) return { items: [], total: 0 };
  return invoke<SearchResponse>("search_files", args);
}

export async function startScan(): Promise<void> {
  requireTauri("Scanning");
  await invoke("start_scan");
}

export async function getSettings(): Promise<Settings> {
  if (!isTauri) return { roots: [], includeProjectFolders: false };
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
