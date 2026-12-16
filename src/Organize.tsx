import { useEffect, useState } from "react";
import {
  applyOrganise,
  applyRename,
  defaultOrganiseTarget,
  previewOrganise,
  previewRename,
  undoOrganise,
  undoRename,
  type OrganisePreviewItem,
  type RenamePreviewItem,
} from "./api";

/**
 * Batch rename + organise modals (Phase 3). Both preview first,
 * confirm, then apply; both offer undo for the last batch. The
 * Rust side re-validates everything, so this UI cannot move a file
 * the preview did not show.
 */
export default function Organize({
  mode,
  paths,
  onClose,
  onDone,
}: {
  mode: "rename" | "organise";
  paths: string[];
  onClose: () => void;
  onDone: (message: string) => void;
}) {
  const [pattern, setPattern] = useState("{name}");
  const [find, setFind] = useState("");
  const [replace, setReplace] = useState("");
  const [target, setTarget] = useState("");
  const [renamePreview, setRenamePreview] = useState<RenamePreviewItem[]>([]);
  const [organisePreview, setOrganisePreview] = useState<OrganisePreviewItem[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirming, setConfirming] = useState(false);

  useEffect(() => {
    if (mode === "organise") {
      defaultOrganiseTarget()
        .then(setTarget)
        .catch(() => setTarget(""));
    }
  }, [mode]);

  useEffect(() => {
    let cancelled = false;
    const timer = window.setTimeout(() => {
      void (async () => {
        try {
          if (mode === "rename") {
            const preview = await previewRename({ paths, pattern, find, replace });
            if (!cancelled) {
              setRenamePreview(preview);
              setError(null);
            }
          } else if (target.trim().length > 0) {
            const preview = await previewOrganise(paths, target);
            if (!cancelled) {
              setOrganisePreview(preview);
              setError(null);
            }
          }
        } catch (e) {
          if (!cancelled) setError(String(e));
        }
      })();
    }, 250);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [mode, paths, pattern, find, replace, target]);

  const collisions = renamePreview.filter((item) => item.collision).length;
  const changed =
    mode === "rename"
      ? renamePreview.filter(
          (item) => item.newPath.toLowerCase() !== item.oldPath.toLowerCase(),
        ).length
      : organisePreview.filter(
          (item) => item.newPath.toLowerCase() !== item.oldPath.toLowerCase(),
        ).length;

  const apply = async () => {
    setBusy(true);
    try {
      const result =
        mode === "rename"
          ? await applyRename({ paths, pattern, find, replace })
          : await applyOrganise(paths, target);
      onDone(
        result.message +
          (result.failures.length > 0 ? ` ${result.failures.join(" ")}` : ""),
      );
      onClose();
    } catch (e) {
      setError(String(e));
      setConfirming(false);
    } finally {
      setBusy(false);
    }
  };

  const undo = async () => {
    setBusy(true);
    try {
      const result = mode === "rename" ? await undoRename() : await undoOrganise();
      onDone(
        result.message +
          (result.failures.length > 0 ? ` ${result.failures.join(" ")}` : ""),
      );
      onClose();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="modal-backdrop" role="presentation">
      <section
        className="modal modal-wide"
        role="dialog"
        aria-modal="true"
        aria-labelledby="organize-title"
      >
        <h2 id="organize-title">
          {mode === "rename"
            ? `Rename ${paths.length} file(s)`
            : `Organise ${paths.length} file(s) into folders`}
        </h2>

        {mode === "rename" ? (
          <>
            <label className="field">
              Pattern
              <input
                value={pattern}
                onChange={(e) => setPattern(e.target.value)}
                placeholder="{date}-{name}-{nn}"
                aria-label="Rename pattern"
              />
              <small>
                Tokens: {"{name}"} original name, {"{n}"} / {"{nn}"} number,{" "}
                {"{date}"} modified date, {"{folder}"} folder name, {"{ext}"}{" "}
                extension. The original extension is kept unless you place{" "}
                {"{ext}"} yourself.
              </small>
            </label>
            <div className="field-row">
              <label className="field">
                Find in name
                <input
                  value={find}
                  onChange={(e) => setFind(e.target.value)}
                  placeholder="IMG"
                  aria-label="Find text in file names"
                />
              </label>
              <label className="field">
                Replace with
                <input
                  value={replace}
                  onChange={(e) => setReplace(e.target.value)}
                  placeholder="Photo"
                  aria-label="Replacement text"
                />
              </label>
            </div>
          </>
        ) : (
          <label className="field">
            Target folder
            <input
              value={target}
              onChange={(e) => setTarget(e.target.value)}
              placeholder="Documents\Organised"
              aria-label="Organise target folder"
            />
            <small>
              Files move into Category / Year / Month folders under the target,
              for example Videos\2026\12. Name clashes get a (2), (3) suffix;
              nothing is overwritten.
            </small>
          </label>
        )}

        {error && (
          <div className="banner error" role="alert">
            {error}
          </div>
        )}

        <div className="preview-table-wrap">
          <table className="proc-table">
            <thead>
              <tr>
                <th>Now</th>
                <th>After</th>
              </tr>
            </thead>
            <tbody>
              {mode === "rename"
                ? renamePreview.map((item) => (
                    <tr key={item.oldPath} className={item.collision ? "row-error" : ""}>
                      <td>{item.oldName}</td>
                      <td>
                        {item.newName || "—"}
                        {item.error && <small className="block refuse">{item.error}</small>}
                      </td>
                    </tr>
                  ))
                : organisePreview.map((item) => (
                    <tr key={item.oldPath}>
                      <td className="path">{item.oldPath}</td>
                      <td className="path">{item.newPath}</td>
                    </tr>
                  ))}
            </tbody>
          </table>
        </div>

        {confirming ? (
          <div className="result-box" role="alert">
            {mode === "rename"
              ? `Rename ${changed} file(s) exactly as previewed? Tags, favourites and notes follow the files, and Undo can reverse this batch.`
              : `Move ${changed} file(s) into ${target} exactly as previewed? Tags, favourites and notes follow the files, and Undo can reverse this batch.`}
          </div>
        ) : (
          <p className="muted">
            {changed} of {paths.length} file(s) will change.
            {collisions > 0
              ? ` ${collisions} collision(s) must be resolved before renaming.`
              : ""}
          </p>
        )}

        <div className="modal-actions">
          <button type="button" className="secondary" onClick={() => void undo()} disabled={busy}>
            Undo last {mode === "rename" ? "rename" : "organise"}
          </button>
          <span className="toolbar-spacer" />
          <button type="button" className="secondary" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          {confirming ? (
            <button
              type="button"
              className="primary"
              disabled={busy || changed === 0}
              onClick={() => void apply()}
            >
              {busy ? "Working..." : "Yes, do it"}
            </button>
          ) : (
            <button
              type="button"
              className="primary"
              disabled={busy || changed === 0 || collisions > 0}
              onClick={() => setConfirming(true)}
            >
              {mode === "rename" ? "Rename files" : "Organise files"}
            </button>
          )}
        </div>
      </section>
    </div>
  );
}
