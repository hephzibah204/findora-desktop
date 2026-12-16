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

  const toolsNav: Array<[Section, string, string]> = [
    ["diskmap", "Disk Map", "space"],
    ["cleanup", "Cleanup & Optimizer", "disk · RAM"],
    ["programs", "Installed Programs", "uninstall"],
    ["whatsapp", "WhatsApp Media", "grouped"],
  ];

  return (
    <div
      className={section === "library" ? "app" : "app cleanup-mode"}
      onKeyDown={onKeyDown}
    >
      <aside className="sidebar">
        <div className="logo">
          Find<span>ora</span>
          <i aria-hidden="true" />
        </div>
        <p className="tagline">Every file. One place.</p>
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
                <span>{CATEGORY_LABELS[key]}</span>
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
                <span>{collection.name}</span>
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
            <span>+ New collection</span>
            <span className="nav-meta">saved search</span>
          </button>
        </nav>

        <p className="nav-heading">Tools</p>
        <nav aria-label="Tools">
          {toolsNav.map(([key, label, meta]) => (
            <button
              key={key}
              type="button"
              className={section === key ? "nav-item active" : "nav-item"}
              onClick={() => setSection(key)}
              aria-current={section === key ? "page" : undefined}
            >
              <span>{label}</span>
              <span className="nav-meta">{meta}</span>
            </button>
          ))}
        </nav>
        <div className="sidebar-foot">
          <p>
            Last scan: <strong>{formatDate(stats?.lastScanAt ?? null)}</strong>
          </p>
          <p>
            Index and document text stay on this laptop. Cleanup only touches
            temp/cache you confirm.
          </p>
          <button type="button" className="ghost-light" onClick={() => setShowSettings(true)}>
            Settings
          </button>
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
            <div className="toolbar">
              <div className="search-wrap">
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
                className="primary"
                onClick={() => void beginScan()}
                disabled={scanning}
              >
                {scanning ? "Scanning..." : indexEmpty ? "Scan my folders" : "Rescan"}
              </button>
            </div>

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
                  Grid
                </button>
                <button
                  type="button"
                  className={view === "list" ? "active" : ""}
                  onClick={() => setView("list")}
                >
                  List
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
                <div className={view === "grid" ? "grid" : "list"}>
                  {items.map((item) => (
                    <div
                      key={item.id}
                      data-file-id={item.id}
                      className={selected?.id === item.id ? "card selected" : "card"}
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
                        {item.favourite && (
                          <span className="card-fav" aria-label="Favourite">
                            ★
                          </span>
                        )}
                      </span>
                      <span className="card-info">
                        <span className="card-name">{item.name}</span>
                        <span className="card-sub">
                          {formatBytes(item.sizeBytes)} · {formatDate(item.modifiedAt)}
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
        <h2>Preview</h2>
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
            <dl>
              <dt>Name</dt>
              <dd>{selected.name}</dd>
              <dt>Category</dt>
              <dd>{CATEGORY_LABELS[selected.category] ?? selected.category}</dd>
              <dt>Size</dt>
              <dd>{formatBytes(selected.sizeBytes)}</dd>
              <dt>Modified</dt>
              <dd>{formatDate(selected.modifiedAt)}</dd>
              <dt>Location</dt>
              <dd className="path">{selected.path}</dd>
              {selected.matchedInContent && selected.contentSnippet && (
                <>
                  <dt>Content match</dt>
                  <dd>{selected.contentSnippet}</dd>
                </>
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
                Open file
              </button>
              <button
                type="button"
                className="secondary"
                onClick={() =>
                  void revealPath(selected.path).catch((e) => setError(String(e)))
                }
              >
                Show in Explorer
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
                Copy path
              </button>
              <button
                type="button"
                className="secondary"
                onClick={() => void toggleFavourite(selected)}
              >
                {selected.favourite ? "★ Favourite" : "☆ Favourite"}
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
          <p className="preview-empty">
            Select a file to preview it here. Pictures, videos, audio and PDFs
            preview in place; everything else shows its details, tags and notes.
          </p>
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
