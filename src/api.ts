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
