import { useCallback, useEffect, useMemo, useState } from "react";
import {
  cleanJunk,
  endProcess,
  getSettings,
  getSystemOverview,
  isTauri,
  listCleanupHistory,
  listStartupApps,
  onAutoCleanupDone,
  runScheduledCleanupNow,
  openRecycleBin,
  revealPath,
  scanDuplicates,
  scanJunk,
  setStartupEnabled,
  trashDuplicates,
  type AutoCleanupSettings,
  type CleanResult,
  type CleanupHistoryEntry,
  type DuplicateScanResult,
  type JunkScanResult,
  type ProcessInfo,
  type StartupApp,
  type SystemOverview,
} from "./api";
import { formatDate } from "./format";

const WEEKDAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const CATEGORY_LABELS: Record<string, string> = {
  user_temp: "User temp",
  windows_temp: "Windows temp",
  thumbnail_cache: "Thumbnail cache",
  directx_shader_cache: "DirectX shader cache",
  crash_dumps: "Crash dumps",
  chrome_cache: "Chrome cache",
  edge_cache: "Edge cache",
  firefox_cache: "Firefox cache",
};

function formatBytes(bytes: number): string {
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${bytes} B`;
}

function percent(used: number, total: number): number {
  if (total <= 0) return 0;
  return Math.min(100, Math.round((used / total) * 100));
}

export default function Cleanup() {
  const [overview, setOverview] = useState<SystemOverview | null>(null);
  const [overviewLoading, setOverviewLoading] = useState(false);
  const [startup, setStartup] = useState<StartupApp[]>([]);
  const [junk, setJunk] = useState<JunkScanResult | null>(null);
  const [junkScanning, setJunkScanning] = useState(false);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [cleanConfirm, setCleanConfirm] = useState(false);
  const [cleaning, setCleaning] = useState(false);
  const [cleanResult, setCleanResult] = useState<CleanResult | null>(null);
  const [processToEnd, setProcessToEnd] = useState<ProcessInfo | null>(null);
  const [duplicates, setDuplicates] = useState<DuplicateScanResult | null>(null);
  const [dupScanning, setDupScanning] = useState(false);
  const [dupSelected, setDupSelected] = useState<Set<string>>(new Set());
  const [dupConfirm, setDupConfirm] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [autoCleanup, setAutoCleanup] = useState<AutoCleanupSettings | null>(null);
  const [history, setHistory] = useState<CleanupHistoryEntry[]>([]);
  const [autoConfirm, setAutoConfirm] = useState(false);
  const [autoRunning, setAutoRunning] = useState(false);

  const refreshHistory = useCallback(async () => {
    try {
      setHistory(await listCleanupHistory());
      const settings = await getSettings();
      setAutoCleanup(settings.autoCleanup);
    } catch {
      // History is a report view; the cleaner itself still works.
    }
  }, []);

  const refreshOverview = useCallback(async () => {
    setOverviewLoading(true);
    try {
      setOverview(await getSystemOverview());
    } catch (e) {
      setError(String(e));
    } finally {
      setOverviewLoading(false);
    }
  }, []);

  const refreshStartup = useCallback(async () => {
    try {
      setStartup(await listStartupApps());
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    if (isTauri) {
      void refreshOverview();
      void refreshStartup();
      void refreshHistory();
    }
  }, [refreshOverview, refreshStartup, refreshHistory]);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    void onAutoCleanupDone((event) => {
      setNotice(event.message);
      void refreshHistory();
      void refreshOverview();
    }).then((fn) => {
      unlisten = fn;
    });
    return () => unlisten?.();
  }, [refreshHistory, refreshOverview]);

  const runAutoNow = async () => {
    setAutoRunning(true);
    setError(null);
    try {
      const result = await runScheduledCleanupNow();
      setAutoConfirm(false);
      setNotice(
        `Scheduled categories cleaned. Freed ${formatBytes(result.totalFreedBytes)}.`,
      );
      await refreshHistory();
      await refreshOverview();
    } catch (e) {
      setError(String(e));
    } finally {
      setAutoRunning(false);
    }
  };

  const runJunkScan = async () => {
    setJunkScanning(true);
    setError(null);
    setCleanResult(null);
    try {
      const result = await scanJunk();
      setJunk(result);
      setSelected(
        new Set(
          result.categories
            .filter((c) => c.defaultSelected && !c.scanOnly && c.sizeBytes > 0)
            .map((c) => c.id),
        ),
      );
    } catch (e) {
      setError(String(e));
    } finally {
      setJunkScanning(false);
    }
  };

  const selectedCategories = useMemo(
    () => (junk?.categories ?? []).filter((c) => selected.has(c.id)),
    [junk, selected],
  );
  const selectedBytes = selectedCategories.reduce((sum, c) => sum + c.sizeBytes, 0);

  const runClean = async () => {
    setCleaning(true);
    setError(null);
    try {
      const result = await cleanJunk([...selected]);
      setCleanConfirm(false);
      await runJunkScan();
      setCleanResult(result);
      setNotice(
        `Cleanup finished. Freed ${formatBytes(result.totalFreedBytes)}.`,
      );
      await refreshOverview();
    } catch (e) {
      setError(String(e));
    } finally {
      setCleaning(false);
    }
  };

  const toggleCategory = (id: string) => {
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const confirmEndProcess = async () => {
    if (!processToEnd) return;
    try {
      const message = await endProcess(processToEnd.pid, processToEnd.name);
      setNotice(message);
      setProcessToEnd(null);
      await refreshOverview();
    } catch (e) {
      setError(String(e));
      setProcessToEnd(null);
    }
  };

  const toggleStartup = async (app: StartupApp) => {
    try {
      setStartup(await setStartupEnabled(app.name, !app.enabled));
      setNotice(
        app.enabled
          ? `${app.name} will no longer start with Windows. Its original entry is backed up, so you can switch it back on here.`
          : `${app.name} restored to startup exactly as it was.`,
      );
    } catch (e) {
      setError(String(e));
    }
  };

  const runDuplicateScan = async () => {
    setDupScanning(true);
    setError(null);
    try {
      setDuplicates(await scanDuplicates());
      setDupSelected(new Set());
    } catch (e) {
      setError(String(e));
    } finally {
      setDupScanning(false);
    }
  };

  const toggleDuplicate = (groupIndex: number, path: string) => {
    if (!duplicates) return;
    const group = duplicates.groups[groupIndex];
    setDupSelected((current) => {
      const next = new Set(current);
      if (next.has(path)) {
        next.delete(path);
      } else {
        const selectedInGroup = group.files.filter((f) => next.has(f.path)).length;
        if (selectedInGroup >= group.files.length - 1) {
          setError("At least one copy of each duplicate group must be kept.");
          return current;
        }
        next.add(path);
      }
      return next;
    });
  };

  const dupSelectedBytes = useMemo(() => {
    if (!duplicates) return 0;
    let total = 0;
    for (const group of duplicates.groups) {
      for (const file of group.files) {
        if (dupSelected.has(file.path)) total += file.sizeBytes;
      }
    }
    return total;
  }, [duplicates, dupSelected]);

  const runTrashDuplicates = async () => {
    if (!duplicates) return;
    const groups = duplicates.groups
      .map((group) => ({
        hash: group.hash,
        sizeBytes: group.sizeBytes,
        allPaths: group.files.map((f) => f.path),
        selectedPaths: group.files
          .filter((f) => dupSelected.has(f.path))
          .map((f) => f.path),
      }))
      .filter((g) => g.selectedPaths.length > 0);
    try {
      const result = await trashDuplicates(groups);
      setDupConfirm(false);
      setNotice(
        `Moved ${result.trashedCount} duplicate${result.trashedCount === 1 ? "" : "s"} (${formatBytes(result.freedBytes)}) to the Recycle Bin. Nothing was permanently deleted.`,
      );
      if (result.failures.length > 0) {
        setError(result.failures.join(" "));
      }
      await runDuplicateScan();
    } catch (e) {
      setError(String(e));
      setDupConfirm(false);
    }
  };

  if (!isTauri) {
    return (
      <section className="empty">
        <h1>PC Cleanup needs the desktop app</h1>
        <p>
          Disk, memory, junk scanning, startup apps and duplicates read your
          real PC, so they only run in the Findora desktop app. This browser
          preview shows no sample figures.
        </p>
      </section>
    );
  }

  const memory = overview?.memory;

  return (
    <div className="cleanup">
      <header className="cleanup-head">
        <div>
          <h1>PC Cleanup</h1>
          <p>
            Reclaim disk space from temp files and caches, see what is using
            your RAM, and trim what starts with Windows. Your documents are
            never auto-selected, and nothing here promises magic speed-ups.
          </p>
        </div>
        <button
          type="button"
          className="secondary"
          onClick={() => void refreshOverview()}
          disabled={overviewLoading}
        >
          {overviewLoading ? "Refreshing..." : "Refresh"}
        </button>
      </header>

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


      <section className="panel" aria-labelledby="auto-title">
        <div className="panel-head">
          <h2 id="auto-title">Scheduled auto-cleanup</h2>
          <button
            type="button"
            className="secondary"
            disabled={!autoCleanup || autoCleanup.categoryIds.length === 0}
            onClick={() => setAutoConfirm(true)}
          >
            Run scheduled categories now
          </button>
        </div>
        <p className="muted">
          {autoCleanup
            ? autoCleanup.enabled
              ? `On: every ${WEEKDAYS[autoCleanup.weekday]} at ${String(autoCleanup.hour).padStart(2, "0")}:${String(autoCleanup.minute).padStart(2, "0")} while Findora is running (window or tray). Change it in Settings.`
              : "Off. Turn it on in Settings to clean temp and cache categories automatically once a week while Findora is running."
            : "Reading schedule..."}{" "}
          Scheduled cleanup only ever touches the temp/cache categories in
          Settings — never old installers, duplicates or your files.
        </p>
        {autoCleanup && autoCleanup.categoryIds.length > 0 && (
          <p className="muted">
            Categories:{" "}
            {autoCleanup.categoryIds
              .map((id) => CATEGORY_LABELS[id] ?? id)
              .join(", ")}
            .
          </p>
        )}
        <h3>Cleanup history</h3>
        {history.length === 0 ? (
          <p className="muted">
            No scheduled or manual scheduled-category runs yet. Every run is
            recorded here with what it freed.
          </p>
        ) : (
          <div className="table-wrap">
            <table className="proc-table">
              <thead>
                <tr>
                  <th>When</th>
                  <th>Trigger</th>
                  <th>Categories</th>
                  <th>Freed</th>
                  <th>Skipped</th>
                </tr>
              </thead>
              <tbody>
                {history.map((entry) => (
                  <tr key={entry.id}>
                    <td>{formatDate(entry.ranAt)}</td>
                    <td>{entry.trigger}</td>
                    <td>
                      {entry.categories
                        .map((id) => CATEGORY_LABELS[id] ?? id)
                        .join(", ")}
                    </td>
                    <td>{formatBytes(entry.freedBytes)}</td>
                    <td>{entry.skippedCount.toLocaleString()}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>

      <section className="panel" aria-labelledby="disks-title">
        <h2 id="disks-title">Disks</h2>
        {!overview ? (
          <p className="muted">Reading your drives...</p>
        ) : overview.disks.length === 0 ? (
          <p className="muted">No drives reported by Windows.</p>
        ) : (
          <div className="disk-grid">
            {overview.disks.map((disk) => (
              <div className="disk-card" key={`${disk.mountPoint}-${disk.name}`}>
                <div className="disk-top">
                  <strong>{disk.mountPoint || disk.name}</strong>
                  <span>
                    {formatBytes(disk.availableBytes)} free of{" "}
                    {formatBytes(disk.totalBytes)}
                    {disk.isRemovable ? " · removable" : ""}
                  </span>
                </div>
                <div
                  className="usage-track"
                  role="img"
                  aria-label={`${percent(disk.usedBytes, disk.totalBytes)} percent used`}
                >
                  <div
                    className={
                      percent(disk.usedBytes, disk.totalBytes) >= 90
                        ? "usage-fill danger"
                        : percent(disk.usedBytes, disk.totalBytes) >= 75
                          ? "usage-fill warn"
                          : "usage-fill"
                    }
                    style={{ width: `${percent(disk.usedBytes, disk.totalBytes)}%` }}
                  />
                </div>
                <p className="muted">
                  {formatBytes(disk.usedBytes)} used ·{" "}
                  {percent(disk.usedBytes, disk.totalBytes)}%
                </p>
              </div>
            ))}
          </div>
        )}
      </section>

      <section className="panel" aria-labelledby="junk-title">
        <div className="panel-head">
          <h2 id="junk-title">Junk files</h2>
          <button
            type="button"
            className="primary"
            onClick={() => void runJunkScan()}
            disabled={junkScanning}
          >
            {junkScanning ? "Scanning..." : junk ? "Scan again" : "Scan for junk"}
          </button>
        </div>
        {!junk ? (
          <p className="muted">
            Scan temp folders, browser caches, crash dumps, the Recycle Bin
            and old installers. Scanning only measures; nothing is deleted
            until you review the list and confirm.
          </p>
        ) : (
          <>
            {junk.totalReclaimableBytes === 0 ? (
              <p className="muted">
                Nothing reclaimable found in the temp and cache folders.
                Your PC is already tidy there.
              </p>
            ) : (
              <p className="muted">
                Up to {formatBytes(junk.totalReclaimableBytes)} reclaimable
                across the categories below.
              </p>
            )}
            <ul className="junk-list">
              {junk.categories.map((category) => (
                <li key={category.id} className="junk-item">
                  <label className="junk-main">
                    <input
                      type="checkbox"
                      checked={selected.has(category.id)}
                      disabled={category.scanOnly || category.sizeBytes === 0}
                      onChange={() => toggleCategory(category.id)}
                    />
                    <span>
                      <strong>{category.label}</strong>
                      {category.reviewOnly && !category.scanOnly && (
                        <em className="tag gold">your files, review first</em>
                      )}
                      {category.scanOnly && <em className="tag">scan only</em>}
                      <small>{category.description}</small>
                      <small className="safety">{category.safetyNote}</small>
                      {!category.available && category.unavailableReason && (
                        <small className="safety">{category.unavailableReason}</small>
                      )}
                    </span>
                  </label>
                  <span className="junk-size">
                    <strong>{formatBytes(category.sizeBytes)}</strong>
                    <small>
                      {category.fileCount.toLocaleString()} files
                      {category.skippedCount > 0
                        ? ` · ${category.skippedCount.toLocaleString()} unreadable`
                        : ""}
                    </small>
                    {category.id === "recycle_bin" && (
                      <button
                        type="button"
                        className="link-action"
                        onClick={() =>
                          void openRecycleBin().catch((e) => setError(String(e)))
                        }
                      >
                        Open Recycle Bin
                      </button>
                    )}
                  </span>
                </li>
              ))}
            </ul>
            <div className="panel-actions">
              <span>
                Selected: <strong>{formatBytes(selectedBytes)}</strong>
              </span>
              <button
                type="button"
                className="primary"
                disabled={selectedBytes === 0 || cleaning}
                onClick={() => setCleanConfirm(true)}
              >
                Clean selected
              </button>
            </div>
            {cleanResult && (
              <div className="result-box" role="status">
                <strong>
                  Freed {formatBytes(cleanResult.totalFreedBytes)}
                </strong>
                <ul>
                  {cleanResult.results.map((r) => (
                    <li key={r.id}>
                      {r.label}: {formatBytes(r.freedBytes)} from{" "}
                      {r.deletedCount.toLocaleString()} files
                      {r.skippedCount > 0
                        ? `, ${r.skippedCount.toLocaleString()} skipped (${formatBytes(r.skippedBytes)} locked or protected)`
                        : ""}
                      {r.message ? `. ${r.message}` : ""}
                    </li>
                  ))}
                </ul>
              </div>
            )}
          </>
        )}
      </section>

      <section className="panel" aria-labelledby="ram-title">
        <h2 id="ram-title">Memory (RAM)</h2>
        <p className="muted">
          Windows deliberately uses spare RAM as cache, so high usage with
          plenty available is healthy, not a problem to fix. There is no
          honest one-click RAM booster. What really helps is closing heavy
          apps you are not using and trimming startup apps below.
        </p>
        {!memory ? (
          <p className="muted">Reading memory...</p>
        ) : (
          <>
            <div className="ram-figures">
              <span>
                <strong>{formatBytes(memory.usedBytes)}</strong> used
              </span>
              <span>
                <strong>{formatBytes(memory.availableBytes)}</strong> available
              </span>
              <span>
                <strong>{formatBytes(memory.totalBytes)}</strong> total
              </span>
              <span>
                Swap {formatBytes(memory.swapUsedBytes)} of{" "}
                {formatBytes(memory.swapTotalBytes)}
              </span>
            </div>
            <div
              className="usage-track tall"
              role="img"
              aria-label={`${percent(memory.usedBytes, memory.totalBytes)} percent of RAM used`}
            >
              <div
                className="usage-fill"
                style={{ width: `${percent(memory.usedBytes, memory.totalBytes)}%` }}
              />
            </div>
            <table className="proc-table">
              <thead>
                <tr>
                  <th>App / process</th>
                  <th>PID</th>
                  <th>Memory</th>
                  <th>CPU</th>
                  <th aria-label="Actions" />
                </tr>
              </thead>
              <tbody>
                {(overview?.processes ?? []).map((process) => (
                  <tr key={process.pid}>
                    <td>
                      {process.name}
                      {process.protected && <em className="tag">Windows</em>}
                    </td>
                    <td>{process.pid}</td>
                    <td>{formatBytes(process.memoryBytes)}</td>
                    <td>{process.cpuPercent.toFixed(1)}%</td>
                    <td>
                      <button
                        type="button"
                        className="link-danger"
                        disabled={process.protected}
                        title={
                          process.protected
                            ? "Protected Windows process"
                            : `End ${process.name}`
                        }
                        onClick={() => setProcessToEnd(process)}
                      >
                        End
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
            <p className="muted">
              Top 15 by memory. Ending an app discards its unsaved work, so
              save first. Protected Windows processes cannot be ended here.
            </p>
          </>
        )}
      </section>

      <section className="panel" aria-labelledby="startup-title">
        <h2 id="startup-title">Startup apps</h2>
        <p className="muted">
          Fewer startup apps means a faster sign-in and more free RAM. Your
          own entries (HKCU) can be switched off safely: the original entry
          is backed up and restored exactly if you switch it back on.
          Machine-wide entries (HKLM) need administrator rights, so they are
          listed read-only.
        </p>
        {startup.length === 0 ? (
          <p className="muted">No Run-key startup entries found.</p>
        ) : (
          <ul className="startup-list">
            {startup.map((app) => (
              <li key={`${app.source}-${app.name}`} className="startup-item">
                <span className="startup-main">
                  <strong>{app.name}</strong>
                  <em className="tag">{app.source}</em>
                  {!app.toggleable && (
                    <em className="tag gold">needs admin to change</em>
                  )}
                  <small className="path">{app.command}</small>
                </span>
                <label className="switch-label">
                  <input
                    type="checkbox"
                    checked={app.enabled}
                    disabled={!app.toggleable}
                    onChange={() => void toggleStartup(app)}
                    aria-label={`${app.name} starts with Windows`}
                  />
                  {app.enabled ? "On" : "Off"}
                </label>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section className="panel" aria-labelledby="dup-title">
        <div className="panel-head">
          <h2 id="dup-title">Duplicate files</h2>
          <button
            type="button"
            className="primary"
            onClick={() => void runDuplicateScan()}
            disabled={dupScanning}
          >
            {dupScanning ? "Hashing..." : duplicates ? "Scan again" : "Find duplicates"}
          </button>
        </div>
        <p className="muted">
          Uses your Findora index: files over 1 MB with the same size are
          content-hashed to prove they are identical. Selected copies move
          to the Recycle Bin, never permanent deletion, and at least one
          copy of every group is always kept.
        </p>
        {duplicates && (
          <>
            <p className="muted">
              {duplicates.candidatesTotal.toLocaleString()} same-size
              candidates, {duplicates.filesHashed.toLocaleString()} hashed (
              {formatBytes(duplicates.bytesHashed)}).
              {duplicates.capNote ? ` ${duplicates.capNote}` : ""}
            </p>
            {duplicates.groups.length === 0 ? (
              <p className="muted">
                No identical duplicates found among the hashed files. If the
                index is empty or stale, rescan your folders from the library
                first.
              </p>
            ) : (
              <>
                {duplicates.groups.map((group, groupIndex) => (
                  <div className="dup-group" key={group.hash}>
                    <p>
                      <strong>{group.files.length} identical copies</strong> ·{" "}
                      {formatBytes(group.sizeBytes)} each · reclaim up to{" "}
                      {formatBytes(group.reclaimableBytes)}
                    </p>
                    <ul className="dup-list">
                      {group.files.map((file) => (
                        <li key={file.path}>
                          <label>
                            <input
                              type="checkbox"
                              checked={dupSelected.has(file.path)}
                              onChange={() => toggleDuplicate(groupIndex, file.path)}
                            />
                            <span>
                              <strong>{file.name}</strong>
                              <small className="path">{file.path}</small>
                              <small>
                                {formatBytes(file.sizeBytes)} ·{" "}
                                {new Date(file.modifiedAt * 1000).toLocaleDateString()}
                              </small>
                            </span>
                          </label>
                          <button
                            type="button"
                            className="link-action"
                            onClick={() =>
                              void revealPath(file.path).catch((e) =>
                                setError(String(e)),
                              )
                            }
                          >
                            Show in Explorer
                          </button>
                        </li>
                      ))}
                    </ul>
                  </div>
                ))}
                <div className="panel-actions">
                  <span>
                    Selected:{" "}
                    <strong>
                      {dupSelected.size} files · {formatBytes(dupSelectedBytes)}
                    </strong>
                  </span>
                  <button
                    type="button"
                    className="primary"
                    disabled={dupSelected.size === 0}
                    onClick={() => setDupConfirm(true)}
                  >
                    Move selected to Recycle Bin
                  </button>
                </div>
              </>
            )}
          </>
        )}
      </section>

      {cleanConfirm && (
        <div className="modal-backdrop" role="presentation">
          <section
            className="modal"
            role="dialog"
            aria-modal="true"
            aria-labelledby="clean-confirm-title"
          >
            <h2 id="clean-confirm-title">Clean these categories?</h2>
            <ul className="confirm-list">
              {selectedCategories.map((c) => (
                <li key={c.id}>
                  {c.label}: <strong>{formatBytes(c.sizeBytes)}</strong> (
                  {c.fileCount.toLocaleString()} files)
                  {c.reviewOnly ? " — moves to Recycle Bin" : ""}
                </li>
              ))}
            </ul>
            <p>
              Temp and cache deletion is <strong>permanent</strong>; those
              files do not go to the Recycle Bin. Locked files are skipped
              and reported. Old installers, if selected, move to the Recycle
              Bin instead.
            </p>
            <div className="modal-actions">
              <button
                type="button"
                className="secondary"
                onClick={() => setCleanConfirm(false)}
              >
                Cancel
              </button>
              <button
                type="button"
                className="primary"
                disabled={cleaning}
                onClick={() => void runClean()}
              >
                {cleaning ? "Cleaning..." : `Clean ${formatBytes(selectedBytes)}`}
              </button>
            </div>
          </section>
        </div>
      )}

      {processToEnd && (
        <div className="modal-backdrop" role="presentation">
          <section
            className="modal"
            role="dialog"
            aria-modal="true"
            aria-labelledby="end-process-title"
          >
            <h2 id="end-process-title">End {processToEnd.name}?</h2>
            <p>
              This force-closes <strong>{processToEnd.name}</strong> (PID{" "}
              {processToEnd.pid}, using {formatBytes(processToEnd.memoryBytes)}).
              Unsaved work in that app will be lost.
            </p>
            <div className="modal-actions">
              <button
                type="button"
                className="secondary"
                onClick={() => setProcessToEnd(null)}
              >
                Cancel
              </button>
              <button
                type="button"
                className="primary danger"
                onClick={() => void confirmEndProcess()}
              >
                End {processToEnd.name}
              </button>
            </div>
          </section>
        </div>
      )}

      {dupConfirm && (
        <div className="modal-backdrop" role="presentation">
          <section
            className="modal"
            role="dialog"
            aria-modal="true"
            aria-labelledby="dup-confirm-title"
          >
            <h2 id="dup-confirm-title">Move duplicates to Recycle Bin?</h2>
            <p>
              {dupSelected.size} selected cop
              {dupSelected.size === 1 ? "y" : "ies"} (
              {formatBytes(dupSelectedBytes)}) will move to the Recycle Bin.
              At least one copy of each group stays where it is, and you can
              restore from the Recycle Bin if you change your mind.
            </p>
            <div className="modal-actions">
              <button
                type="button"
                className="secondary"
                onClick={() => setDupConfirm(false)}
              >
                Cancel
              </button>
              <button
                type="button"
                className="primary"
                onClick={() => void runTrashDuplicates()}
              >
                Move to Recycle Bin
              </button>
            </div>
          </section>
        </div>
      )}
          {autoConfirm && autoCleanup && (
        <div className="modal-backdrop" role="presentation">
          <section
            className="modal"
            role="dialog"
            aria-modal="true"
            aria-labelledby="auto-confirm-title"
          >
            <h2 id="auto-confirm-title">Clean scheduled categories now?</h2>
            <p>
              This permanently deletes temp and cache files in:{" "}
              {autoCleanup.categoryIds
                .map((id) => CATEGORY_LABELS[id] ?? id)
                .join(", ")}
              . Locked or in-use files are skipped, temp files under 24 hours
              old are left alone, and the run is recorded in the history above.
            </p>
            <div className="modal-actions">
              <button
                type="button"
                className="secondary"
                onClick={() => setAutoConfirm(false)}
              >
                Cancel
              </button>
              <button
                type="button"
                className="primary"
                disabled={autoRunning}
                onClick={() => void runAutoNow()}
              >
                {autoRunning ? "Cleaning..." : "Clean now"}
              </button>
            </div>
          </section>
        </div>
      )}
    </div>
  );
}
