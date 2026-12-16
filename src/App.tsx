import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  assetUrl,
  getSettings,
  getStats,
  isTauri,
  onFocusSearch,
  onScanProgress,
  openPath,
  revealPath,
  searchFiles,
  startScan,
  updateSettings,
  type FileRecord,
  type ScanProgress,
  type Settings,
  type Stats,
} from "./api";
import Cleanup from "./Cleanup";

const PAGE_SIZE = 120;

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

function formatBytes(bytes: number): string {
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${bytes} B`;
}

function formatDate(unixSecs: number | null): string {
  if (!unixSecs) return "Never";
  return new Date(unixSecs * 1000).toLocaleString(undefined, {
    year: "numeric",
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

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
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [progress, setProgress] = useState<ScanProgress | null>(null);
  const [showSettings, setShowSettings] = useState(false);
  const [section, setSection] = useState<"library" | "cleanup">("library");
  const [newRoot, setNewRoot] = useState("");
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
    [query, category, sort],
  );

  useEffect(() => {
    void refreshStats();
    getSettings()
      .then(setSettings)
      .catch((e) => setError(String(e)));
  }, [refreshStats]);

  useEffect(() => {
    const timer = window.setTimeout(() => void runSearch(0, false), 150);
    return () => window.clearTimeout(timer);
  }, [runSearch]);

  useEffect(() => {
    let unlistenProgress: (() => void) | null = null;
    let unlistenFocus: (() => void) | null = null;
    void onScanProgress((next) => {
      setProgress(next);
      if (next.phase === "done") {
        setNotice(next.message ?? "Scan complete.");
        void refreshStats();
        void runSearch(0, false);
      }
      if (next.phase === "error") {
        setError(next.message ?? "The scan failed.");
        void refreshStats();
      }
    }).then((fn) => {
      unlistenProgress = fn;
    });
    void onFocusSearch(() => searchRef.current?.focus()).then((fn) => {
      unlistenFocus = fn;
    });
    return () => {
      unlistenProgress?.();
      unlistenFocus?.();
    };
  }, [refreshStats, runSearch]);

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
      setNotice("Settings saved. Run a scan to refresh the index.");
    } catch (e) {
      setError(String(e));
    }
  };

  return (
    <div className={section === "cleanup" ? "app cleanup-mode" : "app"} onKeyDown={onKeyDown}>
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
                className={section === "library" && category === key ? "nav-item active" : "nav-item"}
                onClick={() => { setCategory(key); setSection("library"); }}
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
        <p className="nav-heading">PC Cleanup</p>
        <nav aria-label="PC cleanup">
          <button
            type="button"
            className={section === "cleanup" ? "nav-item active" : "nav-item"}
            onClick={() => setSection("cleanup")}
            aria-current={section === "cleanup" ? "page" : undefined}
          >
            <span>Cleanup &amp; Optimizer</span>
            <span className="nav-meta">disk · RAM</span>
          </button>
        </nav>
        <div className="sidebar-foot">
          <p>
            Last scan: <strong>{formatDate(stats?.lastScanAt ?? null)}</strong>
          </p>
          <p>Index stays on this laptop. Cleanup only touches temp/cache you confirm.</p>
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
        ) : (
          <>
        <div className="toolbar">
          <div className="search-wrap">
            <input
              ref={searchRef}
              type="search"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Search every file... try: receipt, type:video, ext:pdf, size:&gt;500mb"
              aria-label="Search all indexed files"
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
            : `${total.toLocaleString()} ${total === 1 ? "file" : "files"} in ${CATEGORY_LABELS[category]}`}
          {items.length < total
            ? ` · showing ${items.length.toLocaleString()}`
            : ""}
        </p>

        {indexEmpty && !loading ? (
          <section className="empty">
            <h1>Your files, in one place</h1>
            <p>
              The index is empty, so there is nothing to search yet. Scan your
              main folders once and Findora will keep the index fresh. Files
              stay exactly where they are.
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
              Nothing in the index matches this search. Try a shorter name, or
              clear a filter chip. If the file is in a folder Findora does not
              scan, add it in Settings and rescan.
            </p>
            <button type="button" className="secondary" onClick={() => setQuery("")}>
              Clear search
            </button>
          </section>
        ) : (
          <>
            <div className={view === "grid" ? "grid" : "list"}>
              {items.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  data-file-id={item.id}
                  className={
                    selected?.id === item.id ? "card selected" : "card"
                  }
                  onClick={() => setSelectedId(item.id)}
                  onDoubleClick={() =>
                    void openPath(item.path).catch((e) => setError(String(e)))
                  }
                >
                  <span className={`thumb ${item.category}`}>
                    {item.category === "pictures" && isTauri ? (
                      <img src={assetUrl(item.path)} alt="" loading="lazy" />
                    ) : (
                      <span>{(item.extension || "file").toUpperCase()}</span>
                    )}
                  </span>
                  <span className="card-info">
                    <span className="card-name">{item.name}</span>
                    <span className="card-sub">
                      {formatBytes(item.sizeBytes)} · {formatDate(item.modifiedAt)}
                    </span>
                    <span className="card-sub path">{item.folder}</span>
                  </span>
                </button>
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
        {selected ? (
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
            </div>
            <p className="hint">
              Arrow keys move, Enter opens, Ctrl+Alt+F summons Findora from
              any app.
            </p>
          </>
        ) : (
          <p className="preview-empty">
            Select a file to preview it here. Pictures, videos, audio and PDFs
            preview in place; everything else shows its details.
          </p>
        )}
      </section>

      {showSettings && settings && (
        <div className="modal-backdrop" role="presentation">
          <section
            className="modal"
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
            <p className="hint">
              Always skipped: Windows, Program Files, AppData, node_modules,
              hidden tool folders and cache/temp folders.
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
