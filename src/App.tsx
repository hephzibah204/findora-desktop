import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  addTag,
  assetUrl,
  createCollection,
  deleteCollection,
  getContentStatus,
  getSettings,
  getStats,
  getWatcherStatus,
  isTauri,
  listCollections,
  onAutoCleanupDone,
  onContentProgress,
  onFocusSearch,
  onIndexChanged,
  onNavigate,
  onScanProgress,
  openPath,
  reindexContent,
  removeTag,
  revealPath,
  searchFiles,
  setFavourite,
  setNote,
  startScan,
  updateCollection,
  updateSettings,
  type Collection,
  type ContentProgress,
  type ContentStatus,
  type FileRecord,
  type ScanProgress,
  type Settings,
  type Stats,
  type WatcherStatus,
} from "./api";
import Cleanup from "./Cleanup";
import DiskMap from "./DiskMap";
import Organize from "./Organize";
import Programs from "./Programs";
import WhatsApp from "./WhatsApp";
import { formatBytes, formatDate } from "./format";

const PAGE_SIZE = 120;

type Section = "library" | "cleanup" | "diskmap" | "programs" | "whatsapp";

const CATEGORY_LABELS: Record<string, string> = {
  all: "All Files",
  videos: "Videos",
  documents: "Documents",
  pictures: "Pictures",
  audio: "Audio",
  archives: "Archives",
  installers: "Installers",
  other: "Other",
  recent: "Recent",
  large: "Large Files",
};

const SIDEBAR_ORDER = [
  "all",
  "videos",
  "documents",
  "pictures",
  "audio",
  "archives",
  "installers",
  "other",
  "recent",
  "large",
];


/** Inline SVG icon set (stroke style, currentColor). No emoji icons. */
function Icon({ name, size = 18 }: { name: string; size?: number }) {
  const paths: Record<string, React.ReactNode> = {
    logo: (<><circle cx="11" cy="11" r="7" /><path d="m21 21-4.3-4.3" /><path d="M11 8v6M8 11h6" /></>),
    all: (<><rect x="3" y="3" width="7" height="7" rx="1.5" /><rect x="14" y="3" width="7" height="7" rx="1.5" /><rect x="3" y="14" width="7" height="7" rx="1.5" /><rect x="14" y="14" width="7" height="7" rx="1.5" /></>),
    videos: (<><rect x="2.5" y="5" width="19" height="14" rx="2.5" /><path d="m10 9.5 5 2.5-5 2.5z" /></>),
    documents: (<><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z" /><path d="M14 3v5h5M9 13h6M9 17h6" /></>),
    pictures: (<><rect x="3" y="4" width="18" height="16" rx="2.5" /><circle cx="9" cy="10" r="1.8" /><path d="m4 18 5.5-5.5 3 3L17 11l3 3" /></>),
    audio: (<><path d="M9 18V6l10-2v11" /><circle cx="6.5" cy="18" r="2.5" /><circle cx="16.5" cy="15" r="2.5" /></>),
    archives: (<><rect x="3" y="4" width="18" height="4.5" rx="1" /><path d="M5 8.5V19a1.5 1.5 0 0 0 1.5 1.5h11A1.5 1.5 0 0 0 19 19V8.5M10 12.5h4" /></>),
    installers: (<><path d="M12 3v10m0 0 4-4m-4 4-4-4" /><path d="M4 17v2.5A1.5 1.5 0 0 0 5.5 21h13A1.5 1.5 0 0 0 20 19.5V17" /></>),
    other: (<><path d="M4 7a2 2 0 0 1 2-2h4l2 2.5h6A2 2 0 0 1 20 9.5v7A2 2 0 0 1 18 18.5H6A2 2 0 0 1 4 16.5z" /></>),
    recent: (<><circle cx="12" cy="12" r="9" /><path d="M12 7v5l3.5 2" /></>),
    large: (<><path d="M12 21c-4 0-7-2.8-7-6.5C5 10 8 7 12 3c4 4 7 7 7 11.5C19 18.2 16 21 12 21z" /></>),
    collection: (<><path d="m12 3 9 5-9 5-9-5z" /><path d="m3 13 9 5 9-5" /></>),
    diskmap: (<><path d="M4 20V10M10 20V4M16 20v-8M21 20H3" /></>),
    cleanup: (<><path d="M5 3v4M3 5h4M19 15v4M17 17h4M12 5l1.8 4.7L18.5 11l-4.7 1.8L12 17.5l-1.8-4.7L5.5 11l4.7-1.3z" /></>),
    programs: (<><rect x="3" y="4" width="18" height="13" rx="2" /><path d="M8 21h8M12 17v4" /></>),
    whatsapp: (<><path d="M21 12a9 9 0 0 1-13.2 8L3 21l1.1-4.6A9 9 0 1 1 21 12z" /><path d="M8.5 10.5c.5 2.5 2.5 4.5 5 5l1.5-1.5 3 1.5c-.5 1.5-1.5 2-3 1.8-4.5-.7-8-4.2-8.7-8.7C6.1 6.1 6.6 5.1 8 4.6l1.5 3z" /></>),
    settings: (<><circle cx="12" cy="12" r="3.2" /><path d="M12 2.8v3M12 18.2v3M2.8 12h3M18.2 12h3M5.5 5.5l2.1 2.1M16.4 16.4l2.1 2.1M18.5 5.5l-2.1 2.1M7.6 16.4l-2.1 2.1" /></>),
    search: (<><circle cx="11" cy="11" r="7" /><path d="m21 21-4.3-4.3" /></>),
    scan: (<><path d="M4 8V5.5A1.5 1.5 0 0 1 5.5 4H8M16 4h2.5A1.5 1.5 0 0 1 20 5.5V8M20 16v2.5a1.5 1.5 0 0 1-1.5 1.5H16M8 20H5.5A1.5 1.5 0 0 1 4 18.5V16M4 12h16" /></>),
    grid: (<><rect x="3.5" y="3.5" width="7" height="7" rx="1.5" /><rect x="13.5" y="3.5" width="7" height="7" rx="1.5" /><rect x="3.5" y="13.5" width="7" height="7" rx="1.5" /><rect x="13.5" y="13.5" width="7" height="7" rx="1.5" /></>),
    list: (<><path d="M9 6h11M9 12h11M9 18h11" /><circle cx="4.5" cy="6" r="1" /><circle cx="4.5" cy="12" r="1" /><circle cx="4.5" cy="18" r="1" /></>),
    star: (<path d="m12 3.5 2.6 5.3 5.9.9-4.3 4.1 1 5.8-5.2-2.7-5.2 2.7 1-5.8L3.5 9.7l5.9-.9z" />),
    open: (<><path d="M14 4h6v6M20 4 11 13" /><path d="M19 13.5V19a1.5 1.5 0 0 1-1.5 1.5h-12A1.5 1.5 0 0 1 4 19V7a1.5 1.5 0 0 1 1.5-1.5H11" /></>),
    folder: (<><path d="M4 7a2 2 0 0 1 2-2h4l2 2.5h6A2 2 0 0 1 20 9.5v7A2 2 0 0 1 18 18.5H6A2 2 0 0 1 4 16.5z" /></>),
    copy: (<><rect x="9" y="9" width="11" height="11" rx="2" /><path d="M5 15H4.5A1.5 1.5 0 0 1 3 13.5v-9A1.5 1.5 0 0 1 4.5 3h9A1.5 1.5 0 0 1 15 4.5V5" /></>),
    organise: (<><path d="M4 6h16M4 12h10M4 18h13" /><path d="m17 15 3 3-3 3" /></>),
    check: (<path d="m4.5 12.5 5 5L19.5 7" />),
  };
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor"
      strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
      {paths[name] ?? paths.other}
    </svg>
  );
}

const CATEGORY_ICONS: Record<string, string> = {
  all: "all", videos: "videos", documents: "documents", pictures: "pictures",
  audio: "audio", archives: "archives", installers: "installers", other: "other",
  recent: "recent", large: "large",
};

const WEEKDAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

const AUTO_CLEANUP_CATEGORIES: Array<[string, string]> = [
  ["user_temp", "User temp"],
  ["windows_temp", "Windows temp"],
  ["thumbnail_cache", "Thumbnail cache"],
  ["directx_shader_cache", "DirectX shader cache"],
  ["crash_dumps", "Crash dumps"],
  ["chrome_cache", "Chrome cache"],
  ["edge_cache", "Edge cache"],
  ["firefox_cache", "Firefox cache"],
];

export default function App() {
  const [stats, setStats] = useState<Stats | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [category, setCategory] = useState("all");
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState("modified");
  const [view, setView] = useState<"grid" | "list">("grid");
  const [items, setItems] = useState<FileRecord[]>([]);
  const [total, setTotal] = useState(0);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [checkedPaths, setCheckedPaths] = useState<Set<string>>(new Set());
  const [folderFilter, setFolderFilter] = useState<string | null>(null);
  const [collections, setCollections] = useState<Collection[]>([]);
  const [activeCollection, setActiveCollection] = useState<string | null>(null);
  const [collectionForm, setCollectionForm] = useState<{
    id: number | null;
    name: string;
    query: string;
  } | null>(null);
  const [organizeMode, setOrganizeMode] = useState<"rename" | "organise" | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [progress, setProgress] = useState<ScanProgress | null>(null);
  const [contentProgress, setContentProgress] = useState<ContentProgress | null>(null);
  const [showSettings, setShowSettings] = useState(false);
  const [watcherStatus, setWatcherStatus] = useState<WatcherStatus | null>(null);
  const [contentStatus, setContentStatus] = useState<ContentStatus | null>(null);
  const [section, setSection] = useState<Section>("library");
  const [newRoot, setNewRoot] = useState("");
  const [tagDraft, setTagDraft] = useState("");
  const [noteDraft, setNoteDraft] = useState<string | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const requestSeq = useRef(0);

  const selected = useMemo(
    () => items.find((item) => item.id === selectedId) ?? items[0] ?? null,
    [items, selectedId],
  );
  const scanning = progress?.phase === "scanning" || (stats?.scanning ?? false);
  const indexEmpty = (stats?.totalCount ?? 0) === 0;

  const refreshStats = useCallback(async () => {
    try {
      setStats(await getStats());
    } catch (e) {
      setError(String(e));
    }
  }, []);

  const refreshCollections = useCallback(async () => {
    try {
      setCollections(await listCollections());
    } catch {
      // Collections are a sidebar extra; search still works.
    }
  }, []);

  const runSearch = useCallback(
    async (offset: number, append: boolean) => {
      const seq = ++requestSeq.current;
      setLoading(true);
      try {
        const response = await searchFiles({
          query,
          category,
          sort,
          limit: PAGE_SIZE,
          offset,
          folderPath: folderFilter,
        });
        if (seq !== requestSeq.current) return;
        setTotal(response.total);
        setItems((previous) =>
          append ? [...previous, ...response.items] : response.items,
        );
        if (!append) {
          setSelectedId(response.items[0]?.id ?? null);
        }
        setError(null);
      } catch (e) {
        if (seq === requestSeq.current) setError(String(e));
      } finally {
        if (seq === requestSeq.current) setLoading(false);
      }
    },
    [query, category, sort, folderFilter],
  );

  useEffect(() => {
    void refreshStats();
    void refreshCollections();
    getSettings()
      .then(setSettings)
      .catch((e) => setError(String(e)));
  }, [refreshStats, refreshCollections]);

  useEffect(() => {
    const timer = window.setTimeout(() => void runSearch(0, false), 150);
    return () => window.clearTimeout(timer);
  }, [runSearch]);

  useEffect(() => {
    const unlisteners: Array<(() => void) | null> = [];
    let indexTimer: number | null = null;
    void onScanProgress((next) => {
      setProgress(next);
      if (next.phase === "done") {
        setNotice(next.message ?? "Scan complete.");
        void refreshStats();
        void refreshCollections();
        void runSearch(0, false);
      }
      if (next.phase === "error") {
        setError(next.message ?? "The scan failed.");
        void refreshStats();
      }
    }).then((fn) => unlisteners.push(fn));
    void onFocusSearch(() => searchRef.current?.focus()).then((fn) =>
      unlisteners.push(fn),
    );
    void onIndexChanged(() => {
      // Watcher applied a batch: refresh counts and results, but
      // coalesce bursts so typing is never disturbed.
      if (indexTimer !== null) window.clearTimeout(indexTimer);
      indexTimer = window.setTimeout(() => {
        void refreshStats();
        void runSearch(0, false);
      }, 600);
    }).then((fn) => unlisteners.push(fn));
    void onContentProgress((next) => {
      setContentProgress(next.phase === "done" ? null : next);
      if (next.phase === "done" && next.total > 0) {
        setNotice(next.message ?? "Document text indexed.");
        void runSearch(0, false);
      }
    }).then((fn) => unlisteners.push(fn));
    void onNavigate((next) => {
      if (["library", "cleanup", "diskmap", "programs", "whatsapp"].includes(next)) {
        setSection(next as Section);
      }
    }).then((fn) => unlisteners.push(fn));
    void onAutoCleanupDone((event) => {
      setNotice(event.message);
    }).then((fn) => unlisteners.push(fn));
    return () => {
      unlisteners.forEach((fn) => fn?.());
      if (indexTimer !== null) window.clearTimeout(indexTimer);
    };
  }, [refreshStats, refreshCollections, runSearch]);

  useEffect(() => {
    if (!showSettings) return;
    getWatcherStatus().then(setWatcherStatus).catch(() => setWatcherStatus(null));
    getContentStatus().then(setContentStatus).catch(() => setContentStatus(null));
  }, [showSettings]);

  const beginScan = useCallback(async () => {
    setError(null);
    setNotice(null);
    try {
      await startScan();
      setProgress({
        phase: "scanning",
        currentRoot: null,
        filesSeen: 0,
        filesIndexed: 0,
        message: null,
      });
    } catch (e) {
      setError(String(e));
    }
  }, []);

  const toggleChip = (token: string) => {
    setActiveCollection(null);
    setQuery((current) => {
      const tokens = current.split(/\s+/).filter(Boolean);
      return tokens.includes(token)
        ? tokens.filter((t) => t !== token).join(" ")
        : [...tokens, token].join(" ");
    });
    searchRef.current?.focus();
  };

  const chips: Array<[string, string]> = [
    ["PDFs", "ext:pdf"],
    ["Videos", "type:video"],
    ["Pictures", "type:picture"],
    ["Over 100 MB", "size:>100mb"],
    ["Downloads", "folder:Downloads"],
    ["Favourites", "fav:yes"],
    [`${new Date().getFullYear()}`, `date:${new Date().getFullYear()}`],
  ];

  const categoryCount = (key: string): { count: number; bytes: number } => {
    if (!stats) return { count: 0, bytes: 0 };
    if (key === "all") return { count: stats.totalCount, bytes: stats.totalBytes };
    if (key === "recent") return { count: stats.recentCount, bytes: 0 };
    if (key === "large") return { count: stats.largeCount, bytes: 0 };
    const found = stats.categories.find((c) => c.category === key);
    return { count: found?.count ?? 0, bytes: found?.totalBytes ?? 0 };
  };

  const moveSelection = (delta: number) => {
    if (items.length === 0) return;
    const index = Math.max(
      0,
      items.findIndex((item) => item.id === selected?.id),
    );
    const next = Math.min(items.length - 1, Math.max(0, index + delta));
    setSelectedId(items[next].id);
    document
      .querySelector(`[data-file-id="${items[next].id}"]`)
      ?.scrollIntoView({ block: "nearest" });
  };

  const onKeyDown = (event: React.KeyboardEvent) => {
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
      event.preventDefault();
      setSection("library");
      searchRef.current?.focus();
      searchRef.current?.select();
      return;
    }
    const target = event.target as HTMLElement;
    const typing = target.tagName === "INPUT" || target.tagName === "TEXTAREA";
    if (event.key === "Enter" && selected && (!typing || target === searchRef.current)) {
      event.preventDefault();
      void openPath(selected.path).catch((e) => setError(String(e)));
      return;
    }
    if (typing) return;
    if (event.key === "ArrowRight") moveSelection(1);
    if (event.key === "ArrowLeft") moveSelection(-1);
    if (event.key === "ArrowDown") moveSelection(view === "grid" ? 4 : 1);
    if (event.key === "ArrowUp") moveSelection(view === "grid" ? -4 : -1);
  };

  const saveSettings = async () => {
    if (!settings) return;
    try {
      const saved = await updateSettings(settings);
      setSettings(saved);
      setShowSettings(false);
      setNotice(
        "Settings saved. Folder watching and content indexing follow the new settings immediately.",
      );
    } catch (e) {
      setError(String(e));
    }
  };

  const applyCollection = (collection: Collection) => {
    setActiveCollection(collection.name);
    setCategory("all");
    setFolderFilter(null);
    setQuery(collection.query);
    setSection("library");
  };

  const saveCollection = async () => {
    if (!collectionForm) return;
    try {
      const next =
        collectionForm.id === null
          ? await createCollection(collectionForm.name, collectionForm.query)
          : await updateCollection(
              collectionForm.id,
              collectionForm.name,
              collectionForm.query,
            );
      setCollections(next);
      setCollectionForm(null);
      setNotice("Smart collection saved.");
    } catch (e) {
      setError(String(e));
    }
  };

  const toggleChecked = (path: string) => {
    setCheckedPaths((current) => {
      const next = new Set(current);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  const patchItem = (path: string, patch: Partial<FileRecord>) => {
    setItems((current) =>
      current.map((item) => (item.path === path ? { ...item, ...patch } : item)),
    );
  };

  const toggleFavourite = async (item: FileRecord) => {
    try {
      await setFavourite(item.path, !item.favourite);
      patchItem(item.path, { favourite: !item.favourite });
      void refreshCollections();
    } catch (e) {
      setError(String(e));
    }
  };

  const submitTag = async () => {
    if (!selected || tagDraft.trim().length === 0) return;
    try {
      const tags = await addTag(selected.path, tagDraft);
      patchItem(selected.path, { tags });
      setTagDraft("");
    } catch (e) {
      setError(String(e));
    }
  };

  const dropTag = async (tag: string) => {
    if (!selected) return;
    try {
      const tags = await removeTag(selected.path, tag);
      patchItem(selected.path, { tags });
    } catch (e) {
      setError(String(e));
    }
  };

  const saveNote = async () => {
    if (!selected || noteDraft === null) return;
    try {
      await setNote(selected.path, noteDraft);
      patchItem(selected.path, { note: noteDraft.trim() || null });
      setNoteDraft(null);
      setNotice("Note saved.");
    } catch (e) {
      setError(String(e));
    }
  };

  const toolsNav: Array<[Section, string, string, string]> = [
    ["cleanup", "PC Cleanup", "disk · RAM", "cleanup"],
    ["diskmap", "Disk Map", "space", "diskmap"],
    ["programs", "Installed Programs", "uninstall", "programs"],
    ["whatsapp", "WhatsApp Media", "grouped", "whatsapp"],
  ];
  const isHome =
    section === "library" && category === "all" && !query.trim() &&
    !folderFilter && !activeCollection && !indexEmpty;
  const pageTitle =
    section === "library"
      ? activeCollection ?? (isHome ? "Home" : CATEGORY_LABELS[category])
      : toolsNav.find(([key]) => key === section)?.[1] ?? "Findora";

  return (
    <div
      className={section === "library" ? "app" : "app cleanup-mode"}
      onKeyDown={onKeyDown}
    >
      <aside className="sidebar">
        <div className="brand">
          <span className="brand-mark"><Icon name="logo" size={24} /></span>
          <span className="brand-text">
            <span className="logo">Find<span>ora</span><i aria-hidden="true" /></span>
            <span className="tagline">Every file. One place.</span>
          </span>
        </div>
        <p className="nav-heading">Library</p>
        <nav aria-label="File categories">
          {SIDEBAR_ORDER.map((key) => {
            const { count, bytes } = categoryCount(key);
            return (
              <button
                key={key}
                type="button"
                className={
                  section === "library" && category === key && !activeCollection
                    ? "nav-item active"
                    : "nav-item"
                }
                onClick={() => {
                  setCategory(key);
                  setActiveCollection(null);
                  setSection("library");
                }}
                aria-current={category === key ? "page" : undefined}
              >
                <span className="nav-icon"><Icon name={CATEGORY_ICONS[key]} size={17} /></span>
                <span className="nav-label">{CATEGORY_LABELS[key]}</span>
                <span className="nav-meta">
                  {count.toLocaleString()}
                  {bytes > 0 ? ` · ${formatBytes(bytes)}` : ""}
                </span>
              </button>
            );
          })}
        </nav>

        <p className="nav-heading">Smart Collections</p>
        <nav aria-label="Smart collections">
          {collections.map((collection) => (
            <div className="collection-row" key={collection.name}>
              <button
                type="button"
                className={
                  section === "library" && activeCollection === collection.name
                    ? "nav-item active"
                    : "nav-item"
                }
                onClick={() => applyCollection(collection)}
                title={collection.query}
              >
                <span className="nav-icon"><Icon name="collection" size={16} /></span>
                <span className="nav-label">{collection.name}</span>
                <span className="nav-meta">{collection.count.toLocaleString()}</span>
              </button>
              {!collection.builtin && (
                <>
                  <button
                    type="button"
                    className="collection-edit"
                    aria-label={`Edit ${collection.name}`}
                    onClick={() =>
                      setCollectionForm({
                        id: collection.id,
                        name: collection.name,
                        query: collection.query,
                      })
                    }
                  >
                    Edit
                  </button>
                  <button
                    type="button"
                    className="collection-edit"
                    aria-label={`Delete ${collection.name}`}
                    onClick={() => {
                      if (collection.id !== null) {
                        void deleteCollection(collection.id)
                          .then(setCollections)
                          .catch((e) => setError(String(e)));
                      }
                    }}
                  >
                    ×
                  </button>
                </>
              )}
            </div>
          ))}
          <button
            type="button"
            className="nav-item"
            onClick={() =>
              setCollectionForm({ id: null, name: "", query: query || "ext:pdf" })
            }
          >
            <span className="nav-icon"><Icon name="collection" size={16} /></span>
            <span className="nav-label">New collection</span>
            <span className="nav-meta">saved search</span>
          </button>
        </nav>

        <p className="nav-heading">Tools</p>
        <nav aria-label="Tools">
          {toolsNav.map(([key, label, meta, icon]) => (
            <button
              key={key}
              type="button"
              className={section === key ? "nav-item active" : "nav-item"}
              onClick={() => setSection(key)}
              aria-current={section === key ? "page" : undefined}
            >
              <span className="nav-icon"><Icon name={icon} size={17} /></span>
              <span className="nav-label">{label}</span>
              <span className="nav-meta">{meta}</span>
            </button>
          ))}
          <button
            type="button"
            className="nav-item"
            onClick={() => setShowSettings(true)}
          >
            <span className="nav-icon"><Icon name="settings" size={17} /></span>
            <span className="nav-label">Settings</span>
            <span className="nav-meta">folders</span>
          </button>
        </nav>
        <div className="sidebar-foot">
          <div className="index-card">
            <span className="index-card-label">
              {scanning ? "Scanning now" : "Index"}
            </span>
            <strong>
              {(stats?.totalCount ?? 0).toLocaleString()} files
              {stats && stats.totalBytes > 0 ? ` · ${formatBytes(stats.totalBytes)}` : ""}
            </strong>
            <span>Last scan: {formatDate(stats?.lastScanAt ?? null)}</span>
            {scanning && (
              <span className="index-progress" aria-hidden="true"><i /></span>
            )}
            <button
              type="button"
              className="scan-button"
              onClick={() => void beginScan()}
              disabled={scanning}
            >
              <Icon name="scan" size={16} />
              {scanning ? "Scanning..." : indexEmpty ? "Scan my folders" : "Scan now"}
            </button>
          </div>
          <p className="privacy-note">
            Index and document text stay on this laptop. Cleanup only touches
            temp/cache you confirm.
          </p>
        </div>
      </aside>

      <main className="main">
        {!isTauri && (
          <div className="banner" role="note">
            Browser preview of the interface. The index is empty here because
            scanning and search run in the desktop app.
          </div>
        )}

        {section === "cleanup" ? (
          <Cleanup />
        ) : section === "diskmap" ? (
          <DiskMap
            onFilterFolder={(path) => {
              setFolderFilter(path);
              setCategory("all");
              setActiveCollection(null);
              setSection("library");
            }}
          />
        ) : section === "programs" ? (
          <Programs />
        ) : section === "whatsapp" ? (
          <WhatsApp />
        ) : (
          <>
            <header className="topbar">
              <div className="topbar-title">
                <h1>{pageTitle}</h1>
                <p>
                  {indexEmpty
                    ? "Scan once, then find anything instantly."
                    : `${(stats?.totalCount ?? 0).toLocaleString()} files indexed on this laptop`}
                </p>
              </div>
              <div className="toolbar">
              <div className="search-wrap">
                <span className="search-icon"><Icon name="search" size={19} /></span>
                <input
                  ref={searchRef}
                  type="search"
                  value={query}
                  onChange={(e) => {
                    setQuery(e.target.value);
                    setActiveCollection(null);
                  }}
                  placeholder="Search names and inside documents... try: receipt, content:balance, tag:school, ext:pdf"
                  aria-label="Search all indexed files and document text"
                  autoFocus
                />
                <kbd>Ctrl K</kbd>
              </div>
              <button
                type="button"
                className="primary scan-cta"
                onClick={() => void beginScan()}
                disabled={scanning}
              >
                <Icon name="scan" size={17} />
                {scanning ? "Scanning..." : indexEmpty ? "Scan my folders" : "Rescan"}
              </button>
              </div>
            </header>

            <div className="chips" aria-label="Quick filters">
              {chips.map(([label, token]) => (
                <button
                  key={token}
                  type="button"
                  className={query.split(/\s+/).includes(token) ? "chip active" : "chip"}
                  onClick={() => toggleChip(token)}
                >
                  {label}
                </button>
              ))}
              {folderFilter && (
                <button
                  type="button"
                  className="chip active"
                  onClick={() => setFolderFilter(null)}
                  title="Clear folder filter"
                >
                  Folder: {folderFilter.split(/[\\/]/).filter(Boolean).pop()} ×
                </button>
              )}
              <span className="toolbar-spacer" />
              <label className="sort-label">
                Sort
                <select value={sort} onChange={(e) => setSort(e.target.value)}>
                  <option value="modified">Newest first</option>
                  <option value="size">Largest first</option>
                  <option value="name">Name A-Z</option>
                </select>
              </label>
              <div className="view-toggle" role="group" aria-label="Result view">
                <button
                  type="button"
                  className={view === "grid" ? "active" : ""}
                  onClick={() => setView("grid")}
                >
                  <Icon name="grid" size={15} /> Grid
                </button>
                <button
                  type="button"
                  className={view === "list" ? "active" : ""}
                  onClick={() => setView("list")}
                >
                  <Icon name="list" size={15} /> List
                </button>
              </div>
            </div>

            {checkedPaths.size > 0 && (
              <div className="selection-bar" role="status">
                <strong>{checkedPaths.size} selected</strong>
                <button
                  type="button"
                  className="secondary"
                  onClick={() => setOrganizeMode("rename")}
                >
                  Batch rename
                </button>
                <button
                  type="button"
                  className="secondary"
                  onClick={() => setOrganizeMode("organise")}
                >
                  Organise into folders
                </button>
                <button
                  type="button"
                  className="link-action"
                  onClick={() => setCheckedPaths(new Set())}
                >
                  Clear selection
                </button>
              </div>
            )}

            {scanning && (
              <div className="scan-bar" role="status">
                <div className="scan-track">
                  <div className="scan-fill" />
                </div>
                <p>
                  Scanning {progress?.currentRoot ?? "your folders"}...{" "}
                  {(progress?.filesSeen ?? 0).toLocaleString()} files seen,{" "}
                  {(progress?.filesIndexed ?? 0).toLocaleString()} indexed. You can
                  keep searching while this runs.
                </p>
              </div>
            )}
            {contentProgress && (
              <div className="scan-bar" role="status">
                <div className="scan-track">
                  <div className="scan-fill" />
                </div>
                <p>
                  Indexing document text locally...{" "}
                  {contentProgress.processed.toLocaleString()} of{" "}
                  {contentProgress.total.toLocaleString()} documents
                  {contentProgress.skipped > 0
                    ? `, ${contentProgress.skipped} skipped`
                    : ""}
                  . Name search keeps working meanwhile.
                </p>
              </div>
            )}
            {error && (
              <div className="banner error" role="alert">
                {error}
              </div>
            )}
            {notice && !error && (
              <div className="banner success" role="status">
                {notice}
              </div>
            )}


            {isHome && stats && (
              <section className="dashboard" aria-label="Library overview">
                <div className="stat-row">
                  {[
                    ["all", "Total files", stats.totalCount, formatBytes(stats.totalBytes)],
                    ["documents", "Documents", categoryCount("documents").count, formatBytes(categoryCount("documents").bytes)],
                    ["pictures", "Pictures", categoryCount("pictures").count, formatBytes(categoryCount("pictures").bytes)],
                    ["videos", "Videos", categoryCount("videos").count, formatBytes(categoryCount("videos").bytes)],
                    ["recent", "Recent", stats.recentCount, "last 30 days"],
                  ].map(([key, label, count, sub]) => (
                    <button
                      key={String(key)}
                      type="button"
                      className="stat-card"
                      onClick={() => { setCategory(String(key)); setActiveCollection(null); }}
                    >
                      <span className={`stat-icon ${key}`}><Icon name={CATEGORY_ICONS[String(key)]} size={20} /></span>
                      <span className="stat-value">{Number(count).toLocaleString()}</span>
                      <span className="stat-label">{label}</span>
                      <span className="stat-sub">{sub}</span>
                    </button>
                  ))}
                </div>

                <div className="dash-columns">
                  <section className="dash-panel" aria-label="Browse by type">
                    <div className="dash-panel-head">
                      <h2>Browse by type</h2>
                      <span>{formatBytes(stats.totalBytes)} indexed</span>
                    </div>
                    <div className="tile-grid">
                      {["documents", "pictures", "videos", "audio", "archives", "installers", "other", "large"].map((key) => {
                        const { count, bytes } = categoryCount(key);
                        const share = stats.totalBytes > 0 && bytes > 0
                          ? Math.max(2, Math.round((bytes / stats.totalBytes) * 100))
                          : 0;
                        return (
                          <button
                            key={key}
                            type="button"
                            className="category-tile"
                            onClick={() => { setCategory(key); setActiveCollection(null); }}
                          >
                            <span className={`tile-icon ${key}`}><Icon name={CATEGORY_ICONS[key]} size={21} /></span>
                            <span className="tile-name">{CATEGORY_LABELS[key]}</span>
                            <span className="tile-meta">
                              {count.toLocaleString()} files{bytes > 0 ? ` · ${formatBytes(bytes)}` : ""}
                            </span>
                            <span className="share-track" aria-hidden="true">
                              <span className={`share-fill ${key}`} style={{ width: `${share}%` }} />
                            </span>
                          </button>
                        );
                      })}
                    </div>
                  </section>

                  <section className="dash-panel" aria-label="Quick actions">
                    <div className="dash-panel-head">
                      <h2>Quick actions</h2>
                      <span>Tools</span>
                    </div>
                    <div className="quick-grid">
                      <button type="button" className="quick-card" onClick={() => void beginScan()} disabled={scanning}>
                        <span className="quick-icon teal"><Icon name="scan" size={21} /></span>
                        <strong>{scanning ? "Scanning..." : "Scan now"}</strong>
                        <span>Refresh the index from your folders</span>
                      </button>
                      <button type="button" className="quick-card" onClick={() => setSection("cleanup")}>
                        <span className="quick-icon gold"><Icon name="cleanup" size={21} /></span>
                        <strong>PC Cleanup</strong>
                        <span>Junk, RAM, startup and duplicates</span>
                      </button>
                      <button type="button" className="quick-card" onClick={() => setSection("diskmap")}>
                        <span className="quick-icon navy"><Icon name="diskmap" size={21} /></span>
                        <strong>Disk Map</strong>
                        <span>See what is taking the space</span>
                      </button>
                      <button
                        type="button"
                        className="quick-card"
                        onClick={() => {
                          setNotice("Tick files in the library, then choose Batch rename or Organise into folders.");
                          searchRef.current?.focus();
                        }}
                      >
                        <span className="quick-icon plum"><Icon name="organise" size={21} /></span>
                        <strong>Organise</strong>
                        <span>Rename or file away selected files</span>
                      </button>
                    </div>
                    <p className="dash-note">
                      Search understands <code>ext:pdf</code>, <code>content:receipt</code>,{" "}
                      <code>tag:school</code>, <code>size:&gt;100mb</code> and{" "}
                      <code>date:2026</code>. Press Ctrl+K from anywhere in Findora.
                    </p>
                  </section>
                </div>
                <h2 className="section-title">
                  {sort === "modified" ? "Latest in your library" : "Files"}
                </h2>
              </section>
            )}

            <p className="result-meta" role="status">
              {loading
                ? "Searching the index..."
                : `${total.toLocaleString()} ${total === 1 ? "file" : "files"}${
                    activeCollection
                      ? ` in ${activeCollection}`
                      : ` in ${CATEGORY_LABELS[category]}`
                  }`}
              {items.length < total
                ? ` · showing ${items.length.toLocaleString()}`
                : ""}
              {folderFilter ? ` · folder ${folderFilter}` : ""}
            </p>

            {indexEmpty && !loading ? (
              <section className="empty">
                <span className="empty-icon"><Icon name="logo" size={34} /></span>
                <h1>Your files, in one place</h1>
                <p>
                  The index is empty, so there is nothing to search yet. Scan your
                  main folders once and Findora will keep the index fresh with
                  live folder watching. Files stay exactly where they are.
                </p>
                {settings && settings.roots.length > 0 && (
                  <ul className="root-list">
                    {settings.roots.map((root) => (
                      <li key={root}>{root}</li>
                    ))}
                  </ul>
                )}
                <button
                  type="button"
                  className="primary large"
                  onClick={() => void beginScan()}
                  disabled={scanning}
                >
                  {scanning ? "Scanning..." : "Scan my folders"}
                </button>
              </section>
            ) : items.length === 0 && !loading ? (
              <section className="empty">
                <span className="empty-icon"><Icon name="search" size={32} /></span>
                <h1>No file matches</h1>
                <p>
                  Nothing in the index matches this search, by name or inside
                  documents. Try a shorter term, or clear a filter chip. If the
                  file is in a folder Findora does not scan, add it in Settings
                  and rescan.
                </p>
                <button
                  type="button"
                  className="secondary"
                  onClick={() => {
                    setQuery("");
                    setFolderFilter(null);
                    setActiveCollection(null);
                  }}
                >
                  Clear search
                </button>
              </section>
            ) : (
              <>
                {view === "list" && (
                  <div className="list-head" aria-hidden="true">
                    <span>File</span><span>Size</span><span>Modified</span><span>Folder</span>
                  </div>
                )}
                <div className={view === "grid" ? "grid" : "list"}>
                  {items.map((item) => (
                    <div
                      key={item.id}
                      data-file-id={item.id}
                      className={`card${selected?.id === item.id ? " selected" : ""}${checkedPaths.has(item.path) ? " checked" : ""}`}
                      onClick={() => setSelectedId(item.id)}
                      onDoubleClick={() =>
                        void openPath(item.path).catch((e) => setError(String(e)))
                      }
                      role="button"
                      tabIndex={0}
                      aria-label={item.name}
                    >
                      <span className={`thumb ${item.category}`}>
                        {item.category === "pictures" && isTauri ? (
                          <img src={assetUrl(item.path)} alt="" loading="lazy" />
                        ) : (
                          <span>{(item.extension || "file").toUpperCase()}</span>
                        )}
                        <label
                          className="card-check"
                          onClick={(e) => e.stopPropagation()}
                          title="Select for batch rename / organise"
                        >
                          <input
                            type="checkbox"
                            checked={checkedPaths.has(item.path)}
                            onChange={() => toggleChecked(item.path)}
                            aria-label={`Select ${item.name}`}
                          />
                        </label>
                        <span className="type-badge">
                          {(item.extension || item.category).toUpperCase()}
                        </span>
                        {item.favourite && (
                          <span className="card-fav" aria-label="Favourite">
                            <Icon name="star" size={16} />
                          </span>
                        )}
                      </span>
                      <span className="card-info">
                        <span className="card-name">{item.name}</span>
                        <span className="card-meta">
                          <span className="card-size">{formatBytes(item.sizeBytes)}</span>
                          <span className="card-date">{formatDate(item.modifiedAt)}</span>
                        </span>
                        <span className="card-sub path">{item.folder}</span>
                        {item.matchedInContent && item.contentSnippet && (
                          <span className="card-snippet">
                            <em className="tag">matched in content</em>{" "}
                            {item.contentSnippet}
                          </span>
                        )}
                        {item.tags.length > 0 && (
                          <span className="card-tags">
                            {item.tags.map((tag) => (
                              <em key={tag} className="tag gold">
                                {tag}
                              </em>
                            ))}
                          </span>
                        )}
                      </span>
                    </div>
                  ))}
                </div>
                {items.length < total && (
                  <button
                    type="button"
                    className="secondary load-more"
                    onClick={() => void runSearch(items.length, true)}
                    disabled={loading}
                  >
                    Load more ({(total - items.length).toLocaleString()} remaining)
                  </button>
                )}
              </>
            )}
          </>
        )}
      </main>

      <section className="preview" aria-label="File preview">
        <div className="preview-head">
          <h2>Preview</h2>
          {selected && section === "library" && (
            <span className={`type-badge static ${selected.category}`}>
              {(selected.extension || selected.category).toUpperCase()}
            </span>
          )}
        </div>
        {selected && section === "library" ? (
          <>
            <div className={`preview-media ${selected.category}`}>
              {selected.category === "pictures" && isTauri ? (
                <img src={assetUrl(selected.path)} alt={selected.name} />
              ) : selected.category === "videos" && isTauri ? (
                <video src={assetUrl(selected.path)} controls preload="metadata" />
              ) : selected.category === "audio" && isTauri ? (
                <audio src={assetUrl(selected.path)} controls preload="metadata" />
              ) : selected.extension === "pdf" && isTauri ? (
                <iframe title={selected.name} src={assetUrl(selected.path)} />
              ) : (
                <span className="preview-ext">
                  {(selected.extension || "file").toUpperCase()}
                </span>
              )}
            </div>
            <h3 className="preview-name">{selected.name}</h3>
            <dl className="meta-grid">
              <div><dt>Category</dt>
              <dd>{CATEGORY_LABELS[selected.category] ?? selected.category}</dd></div>
              <div><dt>Size</dt>
              <dd>{formatBytes(selected.sizeBytes)}</dd></div>
              <div><dt>Modified</dt>
              <dd>{formatDate(selected.modifiedAt)}</dd></div>
              <div className="meta-wide"><dt>Location</dt>
              <dd className="path">{selected.path}</dd></div>
              {selected.matchedInContent && selected.contentSnippet && (
                <div className="meta-wide">
                  <dt>Content match</dt>
                  <dd>{selected.contentSnippet}</dd>
                </div>
              )}
            </dl>
            <div className="actions">
              <button
                type="button"
                className="primary"
                onClick={() =>
                  void openPath(selected.path).catch((e) => setError(String(e)))
                }
              >
                <Icon name="open" size={16} /> Open file
              </button>
              <button
                type="button"
                className="secondary"
                onClick={() =>
                  void revealPath(selected.path).catch((e) => setError(String(e)))
                }
              >
                <Icon name="folder" size={16} /> Show in folder
              </button>
              <button
                type="button"
                className="secondary"
                onClick={() => {
                  void navigator.clipboard
                    .writeText(selected.path)
                    .then(() => setNotice("Path copied."))
                    .catch(() => setError("Could not copy the path."));
                }}
              >
                <Icon name="copy" size={16} /> Copy path
              </button>
              <button
                type="button"
                className="secondary"
                onClick={() => void toggleFavourite(selected)}
              >
                <Icon name="star" size={16} /> {selected.favourite ? "Favourited" : "Favourite"}
              </button>
            </div>

            <div className="preview-meta">
              <h3>Tags</h3>
              <div className="tag-row">
                {selected.tags.map((tag) => (
                  <button
                    key={tag}
                    type="button"
                    className="tag gold tag-button"
                    title={`Remove tag ${tag}`}
                    onClick={() => void dropTag(tag)}
                  >
                    {tag} ×
                  </button>
                ))}
                {selected.tags.length === 0 && (
                  <span className="muted">No tags yet. Search them with tag:name.</span>
                )}
              </div>
              <div className="add-root">
                <input
                  value={tagDraft}
                  onChange={(e) => setTagDraft(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") void submitTag();
                  }}
                  placeholder="Add a tag, e.g. school"
                  aria-label="Add a tag"
                />
                <button type="button" className="secondary" onClick={() => void submitTag()}>
                  Add
                </button>
              </div>
              <h3>Note</h3>
              {noteDraft === null ? (
                <>
                  <p className="muted">{selected.note ?? "No note on this file."}</p>
                  <button
                    type="button"
                    className="link-action"
                    onClick={() => setNoteDraft(selected.note ?? "")}
                  >
                    {selected.note ? "Edit note" : "Add note"}
                  </button>
                </>
              ) : (
                <>
                  <textarea
                    value={noteDraft}
                    onChange={(e) => setNoteDraft(e.target.value)}
                    rows={3}
                    aria-label="File note"
                    placeholder="What is this file for?"
                  />
                  <div className="actions">
                    <button type="button" className="primary" onClick={() => void saveNote()}>
                      Save note
                    </button>
                    <button
                      type="button"
                      className="secondary"
                      onClick={() => setNoteDraft(null)}
                    >
                      Cancel
                    </button>
                  </div>
                </>
              )}
            </div>
            <p className="hint">
              Arrow keys move, Enter opens, Ctrl+Alt+F summons Findora from any
              app. Tick files to batch rename or organise them.
            </p>
          </>
        ) : (
          <div className="preview-empty">
            <span className="empty-icon"><Icon name="pictures" size={30} /></span>
            <p>
              Select a file to preview it here. Pictures, videos, audio and PDFs
              preview in place; everything else shows its details, tags and notes.
            </p>
          </div>
        )}
      </section>

      {organizeMode && (
        <Organize
          mode={organizeMode}
          paths={[...checkedPaths]}
          onClose={() => setOrganizeMode(null)}
          onDone={(message) => {
            setNotice(message);
            setCheckedPaths(new Set());
            void refreshStats();
            void runSearch(0, false);
          }}
        />
      )}

      {collectionForm && (
        <div className="modal-backdrop" role="presentation">
          <section
            className="modal"
            role="dialog"
            aria-modal="true"
            aria-labelledby="collection-title"
          >
            <h2 id="collection-title">
              {collectionForm.id === null ? "New smart collection" : "Edit smart collection"}
            </h2>
            <p className="muted">
              A smart collection is a saved search that stays live as files
              change. Use the same syntax as search: type:, ext:, size:, date:,
              folder:, content:, tag:, fav:.
            </p>
            <label className="field">
              Name
              <input
                value={collectionForm.name}
                onChange={(e) =>
                  setCollectionForm({ ...collectionForm, name: e.target.value })
                }
                placeholder="School receipts"
                aria-label="Collection name"
              />
            </label>
            <label className="field">
              Search
              <input
                value={collectionForm.query}
                onChange={(e) =>
                  setCollectionForm({ ...collectionForm, query: e.target.value })
                }
                placeholder="content:receipt ext:pdf"
                aria-label="Collection search query"
              />
            </label>
            <div className="modal-actions">
              <button
                type="button"
                className="secondary"
                onClick={() => setCollectionForm(null)}
              >
                Cancel
              </button>
              <button type="button" className="primary" onClick={() => void saveCollection()}>
                Save collection
              </button>
            </div>
          </section>
        </div>
      )}

      {showSettings && settings && (
        <div className="modal-backdrop" role="presentation">
          <section
            className="modal modal-wide"
            role="dialog"
            aria-modal="true"
            aria-labelledby="settings-title"
          >
            <h2 id="settings-title">Settings</h2>
            <p className="muted">Folders, live watching, document text and scheduled cleanup.</p>
            <h3>Folders to scan</h3>
            <ul className="settings-roots">
              {settings.roots.map((root) => (
                <li key={root}>
                  <span className="path">{root}</span>
                  <button
                    type="button"
                    className="link-danger"
                    onClick={() =>
                      setSettings({
                        ...settings,
                        roots: settings.roots.filter((r) => r !== root),
                      })
                    }
                  >
                    Remove
                  </button>
                </li>
              ))}
            </ul>
            <div className="add-root">
              <input
                value={newRoot}
                onChange={(e) => setNewRoot(e.target.value)}
                placeholder="Add a folder path, for example D:\Media"
                aria-label="Folder path to add"
              />
              <button
                type="button"
                className="secondary"
                onClick={() => {
                  const value = newRoot.trim();
                  if (value && !settings.roots.includes(value)) {
                    setSettings({ ...settings, roots: [...settings.roots, value] });
                    setNewRoot("");
                  }
                }}
              >
                Add
              </button>
            </div>
            <label className="toggle">
              <input
                type="checkbox"
                checked={settings.includeProjectFolders}
                onChange={(e) =>
                  setSettings({
                    ...settings,
                    includeProjectFolders: e.target.checked,
                  })
                }
              />
              Include code-project folders (off by default, so project assets
              stay out of the library)
            </label>
            <label className="toggle">
              <input
                type="checkbox"
                checked={settings.watchFolders}
                onChange={(e) =>
                  setSettings({ ...settings, watchFolders: e.target.checked })
                }
              />
              Watch folders live, so new and changed files appear without a
              rescan
            </label>
            {watcherStatus && (
              <p className="hint">
                {watcherStatus.enabled
                  ? `Watching ${watcherStatus.watchingRoots.length} folder(s)${
                      watcherStatus.lastEventAt
                        ? `, last change ${formatDate(watcherStatus.lastEventAt)}`
                        : ""
                    }.`
                  : "Folder watching is off."}
                {watcherStatus.lastError ? ` ${watcherStatus.lastError}` : ""}
              </p>
            )}
            <label className="toggle">
              <input
                type="checkbox"
                checked={settings.contentIndexing}
                onChange={(e) =>
                  setSettings({ ...settings, contentIndexing: e.target.checked })
                }
              />
              Index document text locally, so search finds words inside PDFs,
              Word, Excel and PowerPoint files. Text never leaves this laptop.
            </label>
            {contentStatus && (
              <p className="hint">
                {contentStatus.enabled
                  ? `${contentStatus.indexedCount.toLocaleString()} documents have indexed text, ${contentStatus.pendingCount.toLocaleString()} pending.${
                      contentStatus.indexing ? " Indexing now." : ""
                    }`
                  : "Content indexing is off; search matches names and paths only."}{" "}
                {contentStatus.message ?? ""}{" "}
                <button
                  type="button"
                  className="link-action"
                  onClick={() =>
                    void reindexContent().catch((e) => setError(String(e)))
                  }
                >
                  Index now
                </button>
              </p>
            )}
            <label className="toggle">
              <input
                type="checkbox"
                checked={settings.closeToTray}
                onChange={(e) =>
                  setSettings({ ...settings, closeToTray: e.target.checked })
                }
              />
              Close to tray: closing the window keeps Findora running in the
              system tray (off by default; close quits)
            </label>

            <h3>Scheduled auto-cleanup</h3>
            <label className="toggle">
              <input
                type="checkbox"
                checked={settings.autoCleanup.enabled}
                onChange={(e) =>
                  setSettings({
                    ...settings,
                    autoCleanup: {
                      ...settings.autoCleanup,
                      enabled: e.target.checked,
                    },
                  })
                }
              />
              Clean junk automatically once a week while Findora is running
              (window or tray). Only temp/cache categories below; never your
              files, old installers or duplicates.
            </label>
            <div className="field-row">
              <label className="field">
                Day
                <select
                  value={settings.autoCleanup.weekday}
                  onChange={(e) =>
                    setSettings({
                      ...settings,
                      autoCleanup: {
                        ...settings.autoCleanup,
                        weekday: Number(e.target.value),
                      },
                    })
                  }
                >
                  {WEEKDAYS.map((day, index) => (
                    <option key={day} value={index}>
                      {day}
                    </option>
                  ))}
                </select>
              </label>
              <label className="field">
                Time
                <input
                  type="time"
                  value={`${String(settings.autoCleanup.hour).padStart(2, "0")}:${String(
                    settings.autoCleanup.minute,
                  ).padStart(2, "0")}`}
                  onChange={(e) => {
                    const [hour, minute] = e.target.value.split(":").map(Number);
                    setSettings({
                      ...settings,
                      autoCleanup: {
                        ...settings.autoCleanup,
                        hour: hour || 0,
                        minute: minute || 0,
                      },
                    });
                  }}
                />
              </label>
            </div>
            <div className="category-checks">
              {AUTO_CLEANUP_CATEGORIES.map(([id, label]) => (
                <label key={id} className="switch-label">
                  <input
                    type="checkbox"
                    checked={settings.autoCleanup.categoryIds.includes(id)}
                    onChange={(e) =>
                      setSettings({
                        ...settings,
                        autoCleanup: {
                          ...settings.autoCleanup,
                          categoryIds: e.target.checked
                            ? [...settings.autoCleanup.categoryIds, id]
                            : settings.autoCleanup.categoryIds.filter((c) => c !== id),
                        },
                      })
                    }
                  />
                  {label}
                </label>
              ))}
            </div>

            <p className="hint">
              Always skipped while scanning: Windows, Program Files, AppData,
              node_modules, hidden tool folders and cache/temp folders.
            </p>
            <div className="modal-actions">
              <button
                type="button"
                className="secondary"
                onClick={() => setShowSettings(false)}
              >
                Cancel
              </button>
              <button type="button" className="primary" onClick={() => void saveSettings()}>
                Save settings
              </button>
            </div>
          </section>
        </div>
      )}
    </div>
  );
}
