import { useCallback, useEffect, useMemo, useState } from "react";
import {
  diskMap,
  getSystemOverview,
  isTauri,
  openPath,
  revealPath,
  type DiskMapData,
  type FolderSize,
  type SystemOverview,
} from "./api";
import { formatBytes, formatDate } from "./format";

const PALETTE = [
  "#0d1b34",
  "#0f766e",
  "#2dc4af",
  "#b97f10",
  "#e8b74c",
  "#1d4e6b",
  "#12836f",
  "#7a5a00",
  "#274b73",
  "#0a5c50",
];

interface Cell {
  folder: FolderSize;
  x: number;
  y: number;
  w: number;
  h: number;
  color: string;
}

/** Slice-and-dice treemap layout: split the rectangle along its
 * longer side at the area halfway point, recursively. Pure. */
export function layoutTreemap(
  folders: FolderSize[],
  width: number,
  height: number,
): Cell[] {
  const items = folders.filter((f) => f.totalBytes > 0);
  const total = items.reduce((sum, f) => sum + f.totalBytes, 0);
  if (total <= 0 || width <= 0 || height <= 0) return [];
  const cells: Cell[] = [];
  const place = (
    slice: FolderSize[],
    x: number,
    y: number,
    w: number,
    h: number,
    depth: number,
  ) => {
    if (slice.length === 0) return;
    if (slice.length === 1) {
      cells.push({
        folder: slice[0],
        x,
        y,
        w,
        h,
        color: PALETTE[(cells.length + depth) % PALETTE.length],
      });
      return;
    }
    const sliceTotal = slice.reduce((sum, f) => sum + f.totalBytes, 0);
    let acc = 0;
    let split = 1;
    for (let i = 0; i < slice.length - 1; i += 1) {
      acc += slice[i].totalBytes;
      if (acc >= sliceTotal / 2) {
        split = i + 1;
        break;
      }
      split = i + 1;
    }
    const first = slice.slice(0, split);
    const second = slice.slice(split);
    const firstTotal = first.reduce((sum, f) => sum + f.totalBytes, 0);
    const ratio = firstTotal / sliceTotal;
    if (w >= h) {
      place(first, x, y, w * ratio, h, depth + 1);
      place(second, x + w * ratio, y, w * (1 - ratio), h, depth + 1);
    } else {
      place(first, x, y, w, h * ratio, depth + 1);
      place(second, x, y + h * ratio, w, h * (1 - ratio), depth + 1);
    }
  };
  place(items, 0, 0, width, height, 0);
  return cells;
}

export default function DiskMap({
  onFilterFolder,
}: {
  onFilterFolder: (path: string) => void;
}) {
  const [data, setData] = useState<DiskMapData | null>(null);
  const [overview, setOverview] = useState<SystemOverview | null>(null);
  const [trail, setTrail] = useState<string[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const currentRoot = trail.length > 0 ? trail[trail.length - 1] : null;

  const load = useCallback(async (root: string | null) => {
    setLoading(true);
    try {
      setData(await diskMap(root));
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load(currentRoot);
  }, [load, currentRoot]);

  useEffect(() => {
    if (isTauri) {
      getSystemOverview()
        .then(setOverview)
        .catch(() => setOverview(null));
    }
  }, []);

  const cells = useMemo(
    () => layoutTreemap(data?.children ?? [], 100, 56),
    [data],
  );

  const drill = (folder: FolderSize) => {
    if (folder.name === "(files here)") {
      if (currentRoot) onFilterFolder(currentRoot);
      return;
    }
    if (folder.path === currentRoot) {
      onFilterFolder(folder.path);
      return;
    }
    setTrail((current) => [...current, folder.path]);
  };

  if (!isTauri) {
    return (
      <section className="empty">
        <h1>Disk Map needs the desktop app</h1>
        <p>
          The treemap is built from the local index, so it only works in the
          Findora desktop app. This browser preview has no index.
        </p>
      </section>
    );
  }

  return (
    <div className="cleanup">
      <div className="cleanup-head">
        <div>
          <h1>Disk Map</h1>
          <p>
            Where your indexed space goes, folder by folder. Click a block to
            drill in. This reflects the folders Findora scans, not the whole
            drive; system folders are excluded by design.
          </p>
        </div>
        <button
          type="button"
          className="secondary"
          onClick={() => void load(currentRoot)}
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

      {overview && overview.disks.length > 0 && (
        <section className="panel" aria-labelledby="diskmap-drives">
          <h2 id="diskmap-drives">Drives</h2>
          <div className="disk-grid">
            {overview.disks.map((disk) => {
              const usedPercent =
                disk.totalBytes > 0
                  ? Math.min(100, Math.round((disk.usedBytes / disk.totalBytes) * 100))
                  : 0;
              return (
                <div className="disk-card" key={disk.mountPoint}>
                  <div className="disk-top">
                    <strong>{disk.mountPoint}</strong>
                    <span>
                      {formatBytes(disk.availableBytes)} free of{" "}
                      {formatBytes(disk.totalBytes)}
                    </span>
                  </div>
                  <div className="usage-track">
                    <div
                      className={
                        usedPercent >= 90
                          ? "usage-fill danger"
                          : usedPercent >= 75
                            ? "usage-fill warn"
                            : "usage-fill"
                      }
                      style={{ width: `${usedPercent}%` }}
                    />
                  </div>
                </div>
              );
            })}
          </div>
        </section>
      )}

      <section className="panel" aria-labelledby="diskmap-title">
        <div className="panel-head">
          <h2 id="diskmap-title">
            {currentRoot ? currentRoot : "Scan folders overview"}
          </h2>
          {currentRoot && (
            <button
              type="button"
              className="secondary"
              onClick={() => onFilterFolder(currentRoot)}
            >
              Show these files in library
            </button>
          )}
        </div>
        <nav className="breadcrumb" aria-label="Disk map path">
          <button
            type="button"
            className={trail.length === 0 ? "crumb active" : "crumb"}
            onClick={() => setTrail([])}
          >
            Overview
          </button>
          {trail.map((path, index) => (
            <span key={path}>
              <span aria-hidden="true"> / </span>
              <button
                type="button"
                className={index === trail.length - 1 ? "crumb active" : "crumb"}
                onClick={() => setTrail(trail.slice(0, index + 1))}
              >
                {path.split(/[\\/]/).filter(Boolean).pop() ?? path}
              </button>
            </span>
          ))}
        </nav>
        <p className="muted">
          {data
            ? `${data.fileCount.toLocaleString()} indexed files, ${formatBytes(data.totalBytes)} in view.`
            : "Loading the index..."}
        </p>
        {data && data.children.length === 0 ? (
          <p className="muted">
            Nothing indexed here yet. Run a scan from the library first.
          </p>
        ) : (
          <div className="treemap" role="group" aria-label="Folder sizes treemap">
            {cells.map((cell) => (
              <button
                key={cell.folder.path + cell.folder.name}
                type="button"
                className="treemap-cell"
                style={{
                  left: `${cell.x}%`,
                  top: `${(cell.y / 56) * 100}%`,
                  width: `${cell.w}%`,
                  height: `${(cell.h / 56) * 100}%`,
                  background: cell.color,
                }}
                title={`${cell.folder.path} — ${formatBytes(cell.folder.totalBytes)}, ${cell.folder.fileCount.toLocaleString()} files`}
                onClick={() => drill(cell.folder)}
              >
                <span className="treemap-label">
                  {cell.folder.name}
                  <small>
                    {formatBytes(cell.folder.totalBytes)} ·{" "}
                    {cell.folder.fileCount.toLocaleString()} files
                  </small>
                </span>
              </button>
            ))}
          </div>
        )}
      </section>

      <section className="panel" aria-labelledby="diskmap-folders">
        <h2 id="diskmap-folders">Largest folders</h2>
        {data && data.largestFolders.length > 0 ? (
          <table className="proc-table">
            <thead>
              <tr>
                <th>Folder</th>
                <th>Size</th>
                <th>Files</th>
                <th aria-label="Actions" />
              </tr>
            </thead>
            <tbody>
              {data.largestFolders.map((folder) => (
                <tr key={folder.path}>
                  <td className="path">{folder.path}</td>
                  <td>{formatBytes(folder.totalBytes)}</td>
                  <td>{folder.fileCount.toLocaleString()}</td>
                  <td>
                    <button
                      type="button"
                      className="link-action"
                      onClick={() => setTrail([folder.path])}
                    >
                      Drill in
                    </button>{" "}
                    <button
                      type="button"
                      className="link-action"
                      onClick={() => onFilterFolder(folder.path)}
                    >
                      Library
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : (
          <p className="muted">No indexed folders yet.</p>
        )}
      </section>

      <section className="panel" aria-labelledby="diskmap-files">
        <h2 id="diskmap-files">Largest files</h2>
        {data && data.largestFiles.length > 0 ? (
          <table className="proc-table">
            <thead>
              <tr>
                <th>File</th>
                <th>Size</th>
                <th>Modified</th>
                <th aria-label="Actions" />
              </tr>
            </thead>
            <tbody>
              {data.largestFiles.map((file) => (
                <tr key={file.path}>
                  <td>
                    {file.name}
                    <small className="path block">{file.folder}</small>
                  </td>
                  <td>{formatBytes(file.sizeBytes)}</td>
                  <td>{formatDate(file.modifiedAt)}</td>
                  <td>
                    <button
                      type="button"
                      className="link-action"
                      onClick={() =>
                        void openPath(file.path).catch((e) => setError(String(e)))
                      }
                    >
                      Open
                    </button>{" "}
                    <button
                      type="button"
                      className="link-action"
                      onClick={() =>
                        void revealPath(file.path).catch((e) => setError(String(e)))
                      }
                    >
                      Explorer
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : (
          <p className="muted">No indexed files yet.</p>
        )}
      </section>
    </div>
  );
}
