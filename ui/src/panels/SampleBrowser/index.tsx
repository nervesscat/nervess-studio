import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useKept } from "../../lib/useKept";
import { browserApi } from "../../api/browser";
import type { BrowserEntry, BrowserPlace, BrowserQuery, BrowserStatus } from "../../api/types";
import { barAt, barLength, barOf, meterRuns } from "../../lib/meter";
import { currentBeat, useStudio } from "../../store";
import { placeSample, setSamplePayload } from "../Browser/samples";
import { ALL_KEYS, listStep, tempoRange, fmtBpm, fmtSeconds, hasOwnOrder, previewPlan, queryFor, refine, secondsToNextBar, splitTags, subfolders, type View } from "./model";
import { onPreview, preview, previewProgress, stopPreview } from "./preview";
import { Thumb } from "./Thumb";
import { KIT_KINDS, folderPath, loadIntoSelected, loadKit, loadMultisample, selectedSampler } from "./actions";
import { openContextMenu } from "../../overlays/ContextMenu/menu";
import "./sampleBrowser.css";
import { copyText } from "../../overlays/copy";
import { askConfirm, askText } from "../../overlays/questions";
import { Loading } from "../../components/Loading";

const SETTINGS = "nervess.sampleBrowser";

interface Settings {
  sync: boolean;
  keySync: boolean;
  projectKey: string;
  auto: boolean;
  volume: number;
}

function loadSettings(): Settings {
  const d: Settings = { sync: true, keySync: false, projectKey: "", auto: true, volume: 0.8 };
  try {
    return { ...d, ...JSON.parse(localStorage.getItem(SETTINGS) ?? "{}") };
  } catch {
    return d;
  }
}

/**
 * The sample browser: places (the built-in library, imported samples, the user's folders),
 * favourites and recent; search, tags and tempo/key columns; previews that follow the project
 * tempo and key; double-click or drag a sample onto the playlist.
 */
export function SampleBrowser() {
  const [places, setPlaces] = useState<BrowserPlace[]>([]);
  const [view, setView] = useKept<View>("samples.view", { kind: "place", place: "Library" });
  const [text, setText] = useKept("samples.text", "");
  const [tags, setTags] = useKept<string[]>("samples.tags", []);
  const [allTags, setAllTags] = useState<{ tag: string; count: number }[]>([]);
  const [loops, setLoops] = useKept<boolean | undefined>("samples.loops", undefined);
  const [keyFilter, setKeyFilter] = useKept("samples.key", "");
  const [nearTempo, setNearTempo] = useKept("samples.nearTempo", false);
  const [sort, setSort] = useKept<BrowserQuery["sort"]>("samples.sort", "name");
  const [found, setFound] = useState<BrowserEntry[]>([]);
  const [count, setCount] = useState(0);
  /** The header clicked in a list with an order of its own ("sounds like", recent); none: that order. */
  const [ownSort, setOwnSort] = useState<BrowserQuery["sort"] | null>(null);
  const [folderEntries, setFolderEntries] = useState<BrowserEntry[]>([]);
  const [status, setStatus] = useState<BrowserStatus | null>(null);
  const [cursor, setCursor] = useKept<string | null>("samples.cursor", null);
  const [playing, setPlaying] = useState<string | null>(null);
  const [settings, setSettingsState] = useState<Settings>(loadSettings);
  const [error, setError] = useState<string | null>(null);
  /** The studio has listed the samples at least once: before that, an empty list says nothing. */
  const [listed, setListed] = useState(false);
  const listRef = useRef<HTMLDivElement>(null);
  const bpm = useStudio((s) => s.project?.tempo_bpm ?? 120);

  const setSettings = (p: Partial<Settings>) =>
    setSettingsState((s) => {
      const n = { ...s, ...p };
      try {
        localStorage.setItem(SETTINGS, JSON.stringify(n));
      } catch {
        /* private mode */
      }
      return n;
    });

  useEffect(() => onPreview(setPlaying), []);
  useEffect(() => () => stopPreview(), []);

  // The index's revision: poll it, and refresh lists when it moves.
  const revision = status?.revision ?? 0;
  useEffect(() => {
    let live = true;
    const tick = () =>
      browserApi
        .status()
        .then(
          (s) =>
            live &&
            setStatus((old) =>
              old && old.revision === s.revision && old.library_done === s.library_done && old.scanning === s.scanning && old.analysing_done === s.analysing_done ? old : s,
            ),
        )
        .catch(() => {});
    void tick();
    const id = setInterval(tick, 2000);
    return () => {
      live = false;
      clearInterval(id);
    };
  }, []);

  useEffect(() => {
    let live = true;
    browserApi.places().then((p) => live && setPlaces(p)).catch(() => {});
    browserApi.tags().then((t) => live && setAllTags(t.slice(0, 40))).catch(() => {});
    return () => {
      live = false;
    };
  }, [revision]);

  const query = useMemo(
    () => queryFor(view, text, { tags, loops, key: keyFilter || undefined, sort, bpm: nearTempo ? tempoRange(bpm) : null }),
    [view, text, tags, loops, keyFilter, sort, nearTempo, bpm],
  );

  // These come as one list: the search and the filters are applied to it here.
  const ownList = hasOwnOrder(view);
  useEffect(() => {
    let live = true;
    const t = setTimeout(() => {
      const req =
        view.kind === "recent"
          ? browserApi.recent().then((r) => ({ total: r.length, entries: r }))
          : view.kind === "similar"
            ? browserApi.similar(view.path)
            : browserApi.search(query);
      req
        .then((r) => {
          if (!live) return;
          setFound(r.entries);
          setCount(r.total);
          setListed(true);
          setError(null);
        })
        .catch((e) => live && setError(String(e instanceof Error ? e.message : e)));
    }, 120);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [ownList ? null : query, view, revision]);
  useEffect(() => setOwnSort(null), [view]);
  const entries = useMemo(() => (ownList ? refine(found, query, ownSort) : found), [found, ownList, query, ownSort]);
  const total = ownList ? entries.length : count;
  const shownSort = ownList ? ownSort : sort;

  // The folder tree of the current place (all of it, unfiltered).
  const placeName = view.kind === "place" ? view.place : null;
  useEffect(() => {
    if (!placeName) return setFolderEntries([]);
    let live = true;
    browserApi
      .search({ place: placeName, limit: 2000, sort: "path" })
      .then((r) => live && setFolderEntries(r.entries))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [placeName, revision]);

  const folder = view.kind === "place" ? (view.folder ?? "") : "";
  const folders = useMemo(() => subfolders(folderEntries, folder), [folderEntries, folder]);
  const current = entries.find((e) => e.path === cursor) ?? null;

  // Back from another tab or workspace: the sample picked before is in sight again.
  useEffect(() => {
    if (listed && cursor) listRef.current?.querySelector(`[data-path="${CSS.escape(cursor)}"]`)?.scrollIntoView({ block: "nearest" });
  }, [listed]);

  const play = useCallback(
    (e: BrowserEntry) => {
      const st = useStudio.getState();
      // MIDI previews are rendered at the file's own tempo, through the default instruments.
      const plan =
        e.kind === "midi"
          ? { rate: 1, preservePitch: true, loop: false, label: "" }
          : previewPlan(e, bpm, { tempo: settings.sync, key: settings.keySync, projectKey: settings.projectKey });
      // A synced loop joins a playing transport on its next bar.
      const bars = meterRuns(st.project?.time_signature ?? [4, 4], st.project?.meter_changes);
      const delay = st.transport.playing && settings.sync && e.loop && e.bpm ? secondsToNextBar(barAt(bars, currentBeat()).into, bpm, barLength(bars, currentBeat())) : 0;
      preview(e.path, browserApi.audioUrl(e.path), plan, delay, settings.volume);
      st.note("sample_preview", { sample: e.name, place: e.place, bpm: e.bpm ?? null, key: e.key ?? null, synced: plan.label || null });
    },
    [bpm, settings],
  );

  const select = (e: BrowserEntry | null, audition = settings.auto) => {
    if (!e) return;
    setCursor(e.path);
    if (audition) play(e);
    listRef.current?.querySelector(`[data-path="${CSS.escape(e.path)}"]`)?.scrollIntoView({ block: "nearest" });
  };

  const place = (e: BrowserEntry) => {
    const st = useStudio.getState();
    const track = st.project?.tracks.find((t) => t.id === st.selectedTrack) ?? null;
    void placeSample({ path: e.path, name: e.name, seconds: e.seconds }, barOf(st.project, currentBeat()), track);
    void browserApi.touchRecent(e.path).catch(() => {});
  };

  const toggleFav = (e: BrowserEntry) => {
    const on = !e.favourite;
    setFound((list) => list.map((x) => (x.path === e.path ? { ...x, favourite: on } : x)));
    void browserApi.favourite(e.path, on).catch(() => {});
  };

  const editTags = async (e: BrowserEntry) => {
    const text = await askText(`Tags for “${e.name}”`, (e.user_tags ?? []).join(", "), "Save", "Separated by commas");
    if (text === null) return;
    try {
      const r = await browserApi.setUserTags(e.path, splitTags(text));
      setFound((list) => list.map((x) => (x.path === e.path ? { ...x, user_tags: r.user_tags } : x)));
    } catch (err) {
      useStudio.getState().setError(err instanceof Error ? err.message : String(err));
    }
  };

  const onKey = (ev: React.KeyboardEvent) => {
    const i = entries.findIndex((e) => e.path === cursor);
    const step = listStep(ev.key, i, entries.length);
    if (step !== null) {
      select(entries[step] ?? null);
      ev.preventDefault();
      ev.stopPropagation();
      return;
    }
    switch (ev.key) {
      case " ":
        if (playing) stopPreview();
        else if (current) play(current);
        break;
      case "Enter":
        if (current) place(current);
        break;
      case "f":
      case "F":
        if (current) toggleFav(current);
        break;
      case "s":
      case "S":
        if (current?.kind === "audio") setView({ kind: "similar", path: current.path, name: current.name });
        break;
      case "t":
      case "T":
        if (current) void editTags(current);
        break;
      case "Escape":
        stopPreview();
        break;
      default:
        return;
    }
    ev.preventDefault();
    ev.stopPropagation();
  };

  const addPlace = async () => {
    await askText("Add a folder of samples", "~/Music", "Add", "Its full path", async (path) => {
      const p = await browserApi.addPlace(path);
      setPlaces((ps) => [...ps, p]);
      setView({ kind: "place", place: p.name });
    });
  };

  const removePlace = async (name: string) => {
    if (!(await askConfirm(`Remove “${name}” from the browser?`, "Remove", { hint: "Its files stay on disk." }))) return;
    await browserApi.removePlace(name).catch(() => {});
    setPlaces((ps) => ps.filter((p) => p.name !== name));
    setView({ kind: "place", place: "Library" });
  };

  const sortBy = (s: NonNullable<BrowserQuery["sort"]>) => (ownList ? setOwnSort(s === ownSort ? null : s) : setSort(s));

  const kitMenu = (ev: React.MouseEvent, place: string, rel: string) => {
    const p = places.find((x) => x.name === place);
    if (!p) return;
    ev.preventDefault();
    const st = useStudio.getState();
    const selKind = selectedSampler(st.project, st.selectedDevice)?.kind;
    const onSelected = !!selKind && KIT_KINDS.includes(selKind);
    const name = rel.split("/").pop() || place;
    openContextMenu(ev.clientX, ev.clientY, [
      { label: onSelected ? `Load “${name}” as the selected drum device's kit` : `New drum sampler with the “${name}” kit`, run: () => void loadKit(folderPath(p, rel), name) },
      {
        label: selKind === "synth.sampler" ? `Load “${name}” into the selected sampler (note-named zones)` : `New sampler with “${name}” as note-named zones`,
        run: () => void loadMultisample(folderPath(p, rel), name),
      },
      { label: "Copy folder path", run: () => copyText(folderPath(p, rel), "Folder path") },
    ]);
  };

  const rowMenu = (ev: React.MouseEvent, e: BrowserEntry) => {
    ev.preventDefault();
    setCursor(e.path);
    const st = useStudio.getState();
    const sampler = selectedSampler(st.project, st.selectedDevice);
    openContextMenu(ev.clientX, ev.clientY, [
      { label: "Preview", keys: "Space", run: () => play(e) },
      { label: "Place at the playhead", keys: "Enter", run: () => place(e) },
      {
        label: sampler ? (sampler.kind === "synth.sampler" ? `Load into ${sampler.name}` : `Load onto a pad of ${sampler.name}`) : "Load into the selected sampler",
        disabled: !sampler || e.kind !== "audio",
        run: () => void loadIntoSelected(e),
      },
      { label: e.favourite ? "Remove from favourites" : "Add to favourites", keys: "F", run: () => toggleFav(e) },
      { label: "Edit tags…", keys: "T", run: () => void editTags(e) },
      { label: "Find similar sounds", keys: "S", disabled: e.kind !== "audio", run: () => setView({ kind: "similar", path: e.path, name: e.name }) },
      { label: "Copy path", run: () => copyText(e.path, "Path") },
    ]);
  };
  const generating = status && status.library_total > 0;
  const crumbs = folder ? folder.split("/") : [];

  return (
    <div className="sb" data-testid="sample-browser">
      <div className="sb-search">
        <input
          type="search"
          placeholder="Search samples, tags, keys"
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") {
              select(entries[0] ?? null);
              listRef.current?.focus();
              e.preventDefault();
            }
            if (e.key === "Escape") setText("");
            e.stopPropagation();
          }}
        />
      </div>
      <div className="sb-places">
        {places.map((p) => (
          <button
            key={p.name}
            className={`sb-place${view.kind === "place" && view.place === p.name ? " on" : ""}`}
            title={`${p.path}${p.builtin ? "" : "\nRight-click: remove from the browser"}`}
            onClick={() => setView({ kind: "place", place: p.name })}
            onContextMenu={(e) => {
              if (p.builtin) return;
              e.preventDefault();
              void removePlace(p.name);
            }}
          >
            {p.name}
          </button>
        ))}
        <button className={`sb-place${view.kind === "favourites" ? " on" : ""}`} onClick={() => setView({ kind: "favourites" })} title="Favourites">
          ★
        </button>
        <button className={`sb-place${view.kind === "recent" ? " on" : ""}`} onClick={() => setView({ kind: "recent" })} title="Recently used">
          ⟲
        </button>
        <button className="sb-place sb-add" onClick={() => void addPlace()} title="Add a folder">
          +
        </button>
      </div>
      {view.kind === "similar" && (
        <div className="sb-folders">
          Sounds like <b>{view.name}</b>{" "}
          <button className="sb-crumb" title="Back to the library" aria-label="Back to the library" onClick={() => setView({ kind: "place", place: "Library" })}>
            ✕
          </button>
        </div>
      )}
      {view.kind === "place" && (folders.length > 0 || crumbs.length > 0) && (
        <div className="sb-folders">
          <button className="sb-crumb" onClick={() => setView({ kind: "place", place: view.place })} onContextMenu={(ev) => kitMenu(ev, view.place, "")}>
            {view.place}
          </button>
          {crumbs.map((c, i) => (
            <span key={i}>
              {" / "}
              <button
                className="sb-crumb"
                onClick={() => setView({ kind: "place", place: view.place, folder: crumbs.slice(0, i + 1).join("/") })}
                onContextMenu={(ev) => kitMenu(ev, view.place, crumbs.slice(0, i + 1).join("/"))}
              >
                {c}
              </button>
            </span>
          ))}
          <div className="sb-subfolders">
            {folders.map((f) => (
              <button
                key={f}
                className="sb-folder"
                onClick={() => setView({ kind: "place", place: view.place, folder: f })}
                onContextMenu={(ev) => kitMenu(ev, view.place, f)}
                title="Right-click: load as a drum kit"
              >
                {f.split("/").pop()}
              </button>
            ))}
          </div>
        </div>
      )}
      <div className="sb-filters">
        <select value={loops === undefined ? "" : loops ? "loops" : "shots"} onChange={(e) => setLoops(e.target.value === "" ? undefined : e.target.value === "loops")} title="Loops or one-shots">
          <option value="">All</option>
          <option value="loops">Loops</option>
          <option value="shots">One-shots</option>
        </select>
        <select value={keyFilter} onChange={(e) => setKeyFilter(e.target.value)} title="Only samples in this key">
          <option value="">Any key</option>
          {ALL_KEYS.map((k) => (
            <option key={k}>{k}</option>
          ))}
        </select>
        <button className={`sb-tag${shownSort === "taste" ? " on" : ""}`} disabled={ownList} onClick={() => setSort(sort === "taste" ? "name" : "taste")} title="For you: samples most like your favourites and recently used ones first">
          ✦ For you
        </button>
        <label className="sb-toggle" title={`Only samples within 6% of the project tempo (${Math.round(bpm)} BPM)`}>
          <input type="checkbox" checked={nearTempo} onChange={(e) => setNearTempo(e.target.checked)} /> ≈BPM
        </label>
        <label className="sb-toggle" title="Previews of loops follow the project tempo (time-stretched, pitch kept)">
          <input type="checkbox" checked={settings.sync} onChange={(e) => setSettings({ sync: e.target.checked })} /> Sync
        </label>
        <label className="sb-toggle" title="Previews of keyed samples are repitched to this key (one-shots, or loops with Sync off)">
          <input type="checkbox" checked={settings.keySync} onChange={(e) => setSettings({ keySync: e.target.checked })} /> Key
        </label>
        {settings.keySync && (
          <select value={settings.projectKey} onChange={(e) => setSettings({ projectKey: e.target.value })} title="The key previews are tuned to">
            <option value="">—</option>
            {ALL_KEYS.map((k) => (
              <option key={k}>{k}</option>
            ))}
          </select>
        )}
        <label className="sb-toggle" title="Preview a sample when it is selected">
          <input type="checkbox" checked={settings.auto} onChange={(e) => setSettings({ auto: e.target.checked })} /> Auto
        </label>
        <input
          className="sb-volume"
          type="range"
          min={0}
          max={1}
          step={0.05}
          value={settings.volume}
          onChange={(e) => setSettings({ volume: Number(e.target.value) })}
          title="Preview volume"
        />
      </div>
      {allTags.length > 0 && (
        <div className="sb-tags">
          {allTags.slice(0, 18).map(({ tag }) => (
            <button key={tag} className={`sb-tag${tags.includes(tag) ? " on" : ""}`} onClick={() => setTags((t) => (t.includes(tag) ? t.filter((x) => x !== tag) : [...t, tag]))}>
              {tag}
            </button>
          ))}
        </div>
      )}
      <div className="sb-head">
        <span className="sb-fav" />
        <button className={`sb-col sb-name${shownSort === "name" ? " sorted" : ""}`} onClick={() => sortBy("name")}>
          Name
        </button>
        <span className="sb-thumb" />
        <button className={`sb-col sb-bpm${shownSort === "bpm" ? " sorted" : ""}`} onClick={() => sortBy("bpm")}>
          BPM
        </button>
        <button className={`sb-col sb-key${shownSort === "key" ? " sorted" : ""}`} onClick={() => sortBy("key")}>
          Key
        </button>
        <button className={`sb-col sb-len${shownSort === "seconds" ? " sorted" : ""}`} onClick={() => sortBy("seconds")}>
          Len
        </button>
      </div>
      <div className="sb-list" ref={listRef} tabIndex={0} onKeyDown={onKey}>
        {error && <div className="sb-empty is-error">{error}</div>}
        {!error && !listed && <Loading className="sb-empty" />}
        {!error && listed && entries.length === 0 && (
          <div className="sb-empty">
            {generating
              ? "Building the sample library…"
              : ownList && found.length
                ? "Nothing matches."
                : view.kind === "favourites"
                  ? "No favourites yet: select a sample and press F, or click its star."
                  : view.kind === "recent"
                    ? "Samples you place show up here."
                    : text || tags.length
                      ? "Nothing matches."
                      : "No samples here yet."}
          </div>
        )}
        {entries.map((e) => (
          <div
            key={e.path}
            data-path={e.path}
            className={`sb-row${!e.bpm && !e.key ? " is-plain" : ""}${e.path === cursor ? " is-cursor" : ""}${e.path === playing ? " playing" : ""}`}
            draggable
            onDragStart={(ev) => {
              setSamplePayload(ev.dataTransfer, { path: e.path, name: e.name, seconds: e.seconds });
              void browserApi.touchRecent(e.path).catch(() => {});
            }}
            onClick={() => select(e)}
            onDoubleClick={() => place(e)}
            onContextMenu={(ev) => rowMenu(ev, e)}
            title={`${e.place}/${e.rel}\n${e.tags.join(", ")}${e.user_tags?.length ? `\nYour tags: ${e.user_tags.join(", ")}` : ""}\nClick: preview · Double-click or Enter: place at the playhead · Drag onto the playlist · F: favourite · Right-click: more`}
          >
            <button
              className={`sb-fav${e.favourite ? " on" : ""}`}
              onClick={(ev) => {
                ev.stopPropagation();
                toggleFav(e);
              }}
              aria-label={e.favourite ? "Unfavourite" : "Favourite"}
            >
              {e.favourite ? "★" : "☆"}
            </button>
            <span className={`sb-icon ${e.kind === "midi" ? "midi" : e.loop ? "loop" : "shot"}`}>{e.kind === "midi" ? "♫" : e.loop ? "∞" : "•"}</span>
            <span className="sb-name">
              {e.name}
              {e.user_tags?.map((t) => (
                <span key={t} className="sb-utag">
                  {t}
                </span>
              ))}
            </span>
            {e.kind === "audio" ? <Thumb path={e.path} modified={e.modified} /> : <span className="sb-thumb" />}
            <span className="sb-bpm">{e.bpm ? fmtBpm(e.bpm) : ""}</span>
            <span className="sb-key">{e.key ?? ""}</span>
            <span className="sb-len">{fmtSeconds(e.seconds)}</span>
          </div>
        ))}
      </div>
      {current && current.kind === "audio" && <Detail entry={current} playing={playing === current.path} />}
      <div className="sb-status">
        {generating ? (
          <span>
            Building library {status.library_done}/{status.library_total}…
          </span>
        ) : current ? (
          <span>
            {current.name} · {current.category || current.place} · {current.sample_rate ? `${current.sample_rate / 1000} kHz ${current.channels === 1 ? "mono" : "stereo"}` : "MIDI"}
            {playing === current.path && previewPlan(current, bpm, { tempo: settings.sync, key: settings.keySync, projectKey: settings.projectKey }).label
              ? ` · ${previewPlan(current, bpm, { tempo: settings.sync, key: settings.keySync, projectKey: settings.projectKey }).label}`
              : ""}
          </span>
        ) : (
          <span>
            {listed && `${total} ${total === 1 ? "file" : "files"}`}
            {status?.analysing_total ? ` · analysing ${status.analysing_done}/${status.analysing_total}…` : status?.scanning ? " · scanning…" : ""}
          </span>
        )}
      </div>
    </div>
  );
}

/** The selected sample's waveform, wide, with the preview's playhead. */
function Detail({ entry, playing }: { entry: BrowserEntry; playing: boolean }) {
  const [progress, setProgress] = useState<number | null>(null);
  useEffect(() => {
    if (!playing) return setProgress(null);
    let id = 0;
    const tick = () => {
      setProgress(previewProgress());
      id = requestAnimationFrame(tick);
    };
    id = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(id);
  }, [playing]);
  return (
    <div className="sb-detail" title="Click a row to preview; the bar shows where it is">
      <Thumb path={entry.path} modified={entry.modified} buckets={200} progress={progress} className="sb-wave" />
    </div>
  );
}
