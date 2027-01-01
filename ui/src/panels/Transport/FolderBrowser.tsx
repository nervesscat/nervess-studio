import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { FolderListing } from "../../api/types";
import { askText } from "../../overlays/questions";
import { when } from "../../lib/when";

/** A folder on the studio's disk: places on the left, subfolders and projects on the right.
 * Works the same in a browser and the desktop shell (the studio lists the folder). */
export function FolderBrowser({
  dir,
  onDir,
  selected,
  onPick,
  onOpen,
  canMakeFolder,
}: {
  /** The folder shown; "" for the studio's projects folder. */
  dir: string;
  onDir: (dir: string) => void;
  selected: string;
  onPick: (path: string) => void;
  onOpen: (path: string) => void;
  canMakeFolder?: boolean;
}) {
  const [listing, setListing] = useState<FolderListing | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    setError(null);
    api.files.browse(dir || undefined).then(
      (l) => {
        if (!live) return;
        setListing(l);
        if (!dir) onDir(l.dir);
      },
      (e) => live && setError(e instanceof Error ? e.message : String(e)),
    );
    return () => {
      live = false;
    };
  }, [dir, onDir]);

  const newFolder = async () => {
    const name = await askText("New folder name", "", "Create");
    if (!name?.trim() || !listing) return;
    try {
      const l = await api.files.makeFolder(`${listing.dir}/${name.trim()}`);
      onDir(l.dir);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <div className="fb">
      <div className="fb-places">
        {listing?.places.map((p) => (
          <button key={p.path} className={`fb-place${listing.dir === p.path ? " on" : ""}`} title={p.path} onClick={() => onDir(p.path)}>
            {p.name}
          </button>
        ))}
      </div>
      <div className="fb-main">
        <div className="fb-bar">
          <button disabled={!listing?.parent} onClick={() => listing?.parent && onDir(listing.parent)} title="Up a folder">
            ↑
          </button>
          <span className="fb-dir" title={listing?.dir}>
            {listing?.dir ?? "…"}
          </span>
          {canMakeFolder && (
            <button onClick={() => void newFolder()} title="New folder here">
              New folder
            </button>
          )}
        </div>
        <div className="fd-list fb-list">
          {listing?.entries.length === 0 && <div className="muted fb-empty">No folders or projects here.</div>}
          {listing?.entries.map((e) => (
            <button
              key={e.path}
              className={`fd-item fb-item${selected === e.path ? " is-selected" : ""}`}
              onClick={() => (e.kind === "folder" ? onDir(e.path) : onPick(e.path))}
              onDoubleClick={() => e.kind === "project" && onOpen(e.path)}
              title={e.path}
            >
              <span className="fb-icon">{e.kind === "folder" ? "▸" : "♪"}</span>
              <span className="fd-name">{e.name}</span>
              <span className="fd-when">{e.modified ? when(e.modified * 1000) : ""}</span>
            </button>
          ))}
        </div>
        {error && <div className="fd-error">{error}</div>}
      </div>
    </div>
  );
}
