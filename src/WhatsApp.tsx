import { useCallback, useEffect, useState } from "react";
import {
  assetUrl,
  getSettings,
  isTauri,
  openPath,
  revealPath,
  updateSettings,
  whatsappMedia,
  type WhatsAppMedia,
} from "./api";
import { formatBytes, formatDate } from "./format";

export default function WhatsApp() {
  const [media, setMedia] = useState<WhatsAppMedia | null>(null);
  const [loading, setLoading] = useState(false);
  const [pickedFolder, setPickedFolder] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setMedia(await whatsappMedia());
      const settings = await getSettings();
      setPickedFolder(settings.whatsappFolder ?? "");
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (isTauri) void load();
  }, [load]);

  const savePickedFolder = async (folder: string | null) => {
    try {
      const settings = await getSettings();
      await updateSettings({ ...settings, whatsappFolder: folder });
      setNotice(
        folder
          ? `WhatsApp media folder set to ${folder}.`
          : "Picked folder cleared. Auto-detection is back on.",
      );
      await load();
    } catch (e) {
      setError(String(e));
    }
  };

  if (!isTauri) {
    return (
      <section className="empty">
        <h1>WhatsApp Media needs the desktop app</h1>
        <p>
          Detection reads WhatsApp Desktop's folders on this laptop, so it only
          works in the Findora desktop app.
        </p>
      </section>
    );
  }

  return (
    <div className="cleanup">
      <div className="cleanup-head">
        <div>
          <h1>WhatsApp Media</h1>
          <p>
            Every picture, video, voice note and document WhatsApp has stored
            on this laptop, grouped in one place. Read-only: files stay
            exactly where WhatsApp put them.
          </p>
        </div>
        <button
          type="button"
          className="secondary"
          onClick={() => void load()}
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

      <section className="panel" aria-labelledby="whatsapp-folder">
        <h2 id="whatsapp-folder">Media folder</h2>
        {media?.found ? (
          <p className="muted">
            Showing <strong className="path">{media.root}</strong> —{" "}
            {media.totalCount.toLocaleString()} files,{" "}
            {formatBytes(media.totalBytes)}. {media.note}
          </p>
        ) : (
          <p className="muted">{media?.note ?? "Looking for WhatsApp media..."}</p>
        )}
        <div className="add-root">
          <input
            value={pickedFolder}
            onChange={(e) => setPickedFolder(e.target.value)}
            placeholder="Or paste a folder path, for example a phone backup: D:\WhatsApp\Media"
            aria-label="WhatsApp media folder path"
          />
          <button
            type="button"
            className="secondary"
            disabled={pickedFolder.trim().length === 0}
            onClick={() => void savePickedFolder(pickedFolder.trim())}
          >
            Use this folder
          </button>
          <button
            type="button"
            className="secondary"
            onClick={() => void savePickedFolder(null)}
          >
            Auto-detect
          </button>
        </div>
      </section>

      {media?.groups.map((group) => (
        <section className="panel" key={group.kind} aria-labelledby={`wa-${group.kind}`}>
          <div className="panel-head">
            <h2 id={`wa-${group.kind}`}>{group.label}</h2>
            <span className="muted">
              {group.count.toLocaleString()} files · {formatBytes(group.totalBytes)}
              {group.items.length < group.count
                ? ` · showing newest ${group.items.length}`
                : ""}
            </span>
          </div>
          <div className="grid wa-grid">
            {group.items.map((item) => (
              <button
                key={item.path}
                type="button"
                className="card"
                onClick={() =>
                  void openPath(item.path).catch(() =>
                    revealPath(item.path).catch((e) => setError(String(e))),
                  )
                }
                title={`${item.path} — click to open`}
              >
                <span className={`thumb ${item.category}`}>
                  {item.category === "pictures" ? (
                    <img
                      src={assetUrl(item.path)}
                      alt=""
                      loading="lazy"
                      onError={(e) => {
                        (e.target as HTMLImageElement).style.display = "none";
                      }}
                    />
                  ) : (
                    <span>{(item.extension || "file").toUpperCase()}</span>
                  )}
                </span>
                <span className="card-info">
                  <span className="card-name">{item.name}</span>
                  <span className="card-sub">
                    {formatBytes(item.sizeBytes)} · {formatDate(item.modifiedAt)}
                  </span>
                </span>
              </button>
            ))}
          </div>
        </section>
      ))}

      {media && !media.found && (
        <section className="empty">
          <h1>No WhatsApp media found</h1>
          <p>
            Findora checked the WhatsApp Desktop locations on this laptop and
            found no media. If WhatsApp lives on your phone, copy its Media
            folder to the laptop and paste that path above.
          </p>
        </section>
      )}
    </div>
  );
}
