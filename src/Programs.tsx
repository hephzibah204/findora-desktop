import { useCallback, useEffect, useMemo, useState } from "react";
import {
  isTauri,
  listPrograms,
  scanLeftovers,
  trashLeftovers,
  uninstallProgram,
  type InstalledProgram,
  type LeftoverFolder,
} from "./api";
import { formatBytes } from "./format";

type SortKey = "name" | "size" | "date";

export default function Programs() {
  const [programs, setPrograms] = useState<InstalledProgram[]>([]);
  const [loading, setLoading] = useState(false);
  const [search, setSearch] = useState("");
  const [sort, setSort] = useState<SortKey>("name");
  const [showSystem, setShowSystem] = useState(false);
  const [toUninstall, setToUninstall] = useState<InstalledProgram | null>(null);
  const [uninstalling, setUninstalling] = useState(false);
  const [leftoverProgram, setLeftoverProgram] = useState<InstalledProgram | null>(null);
  const [leftovers, setLeftovers] = useState<LeftoverFolder[] | null>(null);
  const [leftoverLoading, setLeftoverLoading] = useState(false);
  const [leftoverSelected, setLeftoverSelected] = useState<Set<string>>(new Set());
  const [leftoverConfirm, setLeftoverConfirm] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    setLoading(true);
    try {
      setPrograms(await listPrograms());
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (isTauri) void refresh();
  }, [refresh]);

  const visible = useMemo(() => {
    const needle = search.trim().toLowerCase();
    const filtered = programs.filter((program) => {
      if (!showSystem && program.isSystem) return false;
      if (!needle) return true;
      return (
        program.name.toLowerCase().includes(needle) ||
        (program.publisher ?? "").toLowerCase().includes(needle)
      );
    });
    const sorted = [...filtered];
    if (sort === "size") {
      sorted.sort((a, b) => (b.sizeBytes ?? 0) - (a.sizeBytes ?? 0));
    } else if (sort === "date") {
      sorted.sort((a, b) => (b.installDate ?? "").localeCompare(a.installDate ?? ""));
    } else {
      sorted.sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
    }
    return sorted;
  }, [programs, search, sort, showSystem]);

  const confirmUninstall = async () => {
    if (!toUninstall) return;
    setUninstalling(true);
    try {
      const message = await uninstallProgram(toUninstall.id);
      setNotice(message);
      setLeftoverProgram(toUninstall);
      setToUninstall(null);
    } catch (e) {
      setError(String(e));
      setToUninstall(null);
    } finally {
      setUninstalling(false);
    }
  };

  const runLeftoverScan = async (program: InstalledProgram) => {
    setLeftoverProgram(program);
    setLeftoverLoading(true);
    setLeftovers(null);
    setLeftoverSelected(new Set());
    try {
      setLeftovers(await scanLeftovers(program));
    } catch (e) {
      setError(String(e));
    } finally {
      setLeftoverLoading(false);
    }
  };

  const toggleLeftover = (path: string) => {
    setLeftoverSelected((current) => {
      const next = new Set(current);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  const confirmTrashLeftovers = async () => {
    if (!leftoverProgram) return;
    try {
      const result = await trashLeftovers(leftoverProgram, [...leftoverSelected]);
      setLeftoverConfirm(false);
      setNotice(
        `Moved ${result.trashedCount} leftover folder(s) to the Recycle Bin, freeing ${formatBytes(result.freedBytes)}.` +
          (result.failures.length > 0 ? ` ${result.failures.join(" ")}` : ""),
      );
      await runLeftoverScan(leftoverProgram);
    } catch (e) {
      setError(String(e));
      setLeftoverConfirm(false);
    }
  };

  if (!isTauri) {
    return (
      <section className="empty">
        <h1>Programs needs the desktop app</h1>
        <p>
          Installed programs are read from this laptop's registry, so the
          uninstaller only works in the Findora desktop app.
        </p>
      </section>
    );
  }

  return (
    <div className="cleanup">
      <div className="cleanup-head">
        <div>
          <h1>Installed Programs</h1>
          <p>
            Everything Windows has registered, with size and install date.
            Uninstalling runs the program's own uninstaller after you confirm;
            Findora refuses script-based or unverifiable uninstall commands
            and says why. Afterwards it can scan for leftover folders.
          </p>
        </div>
        <button
          type="button"
          className="secondary"
          onClick={() => void refresh()}
          disabled={loading}
        >
          {loading ? "Loading..." : "Refresh"}
        </button>
      </div>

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

      <section className="panel" aria-labelledby="programs-title">
        <div className="panel-head">
          <h2 id="programs-title">
            {visible.length.toLocaleString()} programs
            {showSystem ? "" : " (system components hidden)"}
          </h2>
        </div>
        <div className="programs-tools">
          <input
            type="search"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="Search programs or publishers..."
            aria-label="Search installed programs"
          />
          <label className="sort-label">
            Sort
            <select value={sort} onChange={(e) => setSort(e.target.value as SortKey)}>
              <option value="name">Name A-Z</option>
              <option value="size">Largest first</option>
              <option value="date">Recently installed</option>
            </select>
          </label>
          <label className="switch-label">
            <input
              type="checkbox"
              checked={showSystem}
              onChange={(e) => setShowSystem(e.target.checked)}
            />
            Show system / Microsoft components
          </label>
        </div>

        {loading ? (
          <p className="muted">Reading the uninstall registry...</p>
        ) : visible.length === 0 ? (
          <p className="muted">
            No programs match. {showSystem ? "" : "Try showing system components."}
          </p>
        ) : (
          <table className="proc-table">
            <thead>
              <tr>
                <th>Program</th>
                <th>Publisher</th>
                <th>Version</th>
                <th>Size</th>
                <th>Installed</th>
                <th aria-label="Actions" />
              </tr>
            </thead>
            <tbody>
              {visible.map((program) => (
                <tr key={program.id}>
                  <td>
                    <strong>{program.name}</strong>
                    {program.isSystem && <span className="tag gold">system</span>}
                    {program.installLocation && (
                      <small className="path block">{program.installLocation}</small>
                    )}
                    {!program.canUninstall && program.refuseReason && (
                      <small className="block refuse">{program.refuseReason}</small>
                    )}
                  </td>
                  <td>{program.publisher ?? "—"}</td>
                  <td>{program.version ?? "—"}</td>
                  <td>
                    {program.sizeBytes != null ? formatBytes(program.sizeBytes) : "—"}
                  </td>
                  <td>{program.installDate ?? "—"}</td>
                  <td className="row-actions">
                    <button
                      type="button"
                      className="link-danger"
                      disabled={!program.canUninstall}
                      title={program.refuseReason ?? undefined}
                      onClick={() => setToUninstall(program)}
                    >
                      Uninstall
                    </button>
                    <button
                      type="button"
                      className="link-action"
                      onClick={() => void runLeftoverScan(program)}
                    >
                      Leftovers
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>

      {leftoverProgram && (
        <section className="panel" aria-labelledby="leftovers-title">
          <div className="panel-head">
            <h2 id="leftovers-title">Leftovers for {leftoverProgram.name}</h2>
            <button
              type="button"
              className="secondary"
              onClick={() => {
                setLeftoverProgram(null);
                setLeftovers(null);
              }}
            >
              Close
            </button>
          </div>
          <p className="muted">
            Folders in AppData, ProgramData and Program Files whose names match
            this program, plus its install folder if it still exists. Nothing
            is removed until you select folders and confirm; selected folders
            go to the Recycle Bin.
          </p>
          {leftoverLoading ? (
            <p className="muted">Scanning for leftover folders...</p>
          ) : leftovers === null ? (
            <button
              type="button"
              className="primary"
              onClick={() => void runLeftoverScan(leftoverProgram)}
            >
              Scan for leftovers
            </button>
          ) : leftovers.length === 0 ? (
            <p className="muted">
              No matching leftover folders found. The uninstaller cleaned up
              after itself.
            </p>
          ) : (
            <>
              <ul className="junk-list">
                {leftovers.map((folder) => (
                  <li key={folder.path} className="junk-item">
                    <label className="junk-main">
                      <input
                        type="checkbox"
                        checked={leftoverSelected.has(folder.path)}
                        onChange={() => toggleLeftover(folder.path)}
                      />
                      <span>
                        <strong className="path">{folder.path}</strong>
                        <small>
                          {folder.location} · {folder.fileCount.toLocaleString()} files
                        </small>
                      </span>
                    </label>
                    <span className="junk-size">
                      <strong>{formatBytes(folder.sizeBytes)}</strong>
                    </span>
                  </li>
                ))}
              </ul>
              <div className="panel-actions">
                <span>
                  {leftoverSelected.size} folder(s) selected,{" "}
                  {formatBytes(
                    leftovers
                      .filter((f) => leftoverSelected.has(f.path))
                      .reduce((sum, f) => sum + f.sizeBytes, 0),
                  )}
                </span>
                <button
                  type="button"
                  className="primary danger"
                  disabled={leftoverSelected.size === 0}
                  onClick={() => setLeftoverConfirm(true)}
                >
                  Move selected to Recycle Bin
                </button>
              </div>
            </>
          )}
        </section>
      )}

      {toUninstall && (
        <div className="modal-backdrop" role="presentation">
          <section
            className="modal"
            role="dialog"
            aria-modal="true"
            aria-labelledby="uninstall-title"
          >
            <h2 id="uninstall-title">Uninstall {toUninstall.name}?</h2>
            <p>
              This starts the program's own uninstaller
              {toUninstall.publisher ? ` (${toUninstall.publisher})` : ""}.
              Follow its prompts to finish. Save your work in that program
              first; uninstalling cannot be undone from Findora.
            </p>
            {toUninstall.isSystem && (
              <p className="refuse">
                This is flagged as a system/Microsoft component. Removing it may
                break other software or Windows features.
              </p>
            )}
            <div className="modal-actions">
              <button
                type="button"
                className="secondary"
                onClick={() => setToUninstall(null)}
              >
                Cancel
              </button>
              <button
                type="button"
                className="primary danger"
                disabled={uninstalling}
                onClick={() => void confirmUninstall()}
              >
                {uninstalling ? "Starting..." : `Uninstall ${toUninstall.name}`}
              </button>
            </div>
          </section>
        </div>
      )}

      {leftoverConfirm && leftoverProgram && (
        <div className="modal-backdrop" role="presentation">
          <section
            className="modal"
            role="dialog"
            aria-modal="true"
            aria-labelledby="leftover-confirm-title"
          >
            <h2 id="leftover-confirm-title">Move leftovers to Recycle Bin?</h2>
            <p>
              These {leftoverSelected.size} folder(s) for {leftoverProgram.name}{" "}
              will move to the Recycle Bin, where they can still be restored:
            </p>
            <ul className="confirm-list">
              {[...leftoverSelected].map((path) => (
                <li key={path} className="path">
                  {path}
                </li>
              ))}
            </ul>
            <div className="modal-actions">
              <button
                type="button"
                className="secondary"
                onClick={() => setLeftoverConfirm(false)}
              >
                Cancel
              </button>
              <button
                type="button"
                className="primary danger"
                onClick={() => void confirmTrashLeftovers()}
              >
                Move to Recycle Bin
              </button>
            </div>
          </section>
        </div>
      )}
    </div>
  );
}
