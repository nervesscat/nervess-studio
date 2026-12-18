import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api } from "../../api/client";
import type { Analysis, ChainPreset, FavKey, ListedUserPreset, Template } from "../../api/types";
import { Segmented } from "../../components";
import { useVirtualRows } from "../../components/useVirtualRows";
import { presetParams } from "../../lib/devices";
import { beatsPerBar } from "../../lib/time";
import { transportNow, useStudio } from "../../store";
import { ownerOf } from "../DeviceRack/helpers";
import { FormDialog, type FormDialogProps } from "./FormDialog";
import {
  NO_FILTER,
  chainKey,
  chainSummary,
  distinct,
  filterChains,
  filterPresets,
  parseTags,
  presetEntries,
  targetDevice,
  templateKey,
  templatesByGenre,
  canRevertAudition,
  type PresetEntry,
  type PresetFilter,
} from "./model";
import "./presets.css";
import { presetRowMenu } from "./menu";
import { openContextMenu } from "../../overlays/ContextMenu";
import { EmptyState } from "../../components/EmptyState";

export type PresetTab = "devices" | "chains" | "templates";
const TABS: PresetTab[] = ["devices", "chains", "templates"];
const TAB_LABELS = ["Devices", "Chains", "Templates"];

/** Bars an audition renders, and the note it plays on the track. */
/** A preset row's height (presets.css `.ps-row`), for the virtual list. */
const ROW_H = 20;
const AUDITION_BARS = 2;
const AUDITION_PITCH = 60;
const AUDITION_NOTE_MS = 600;

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
const db = (v: number) => (Number.isFinite(v) ? `${v.toFixed(1)} dB` : "-inf");

export interface PresetsProps {
  /** The tab shown first. */
  initialTab?: PresetTab;
}

/**
 * The preset browser: device presets (factory and the user's), whole-track chains and project
 * templates, with search, filters and favourites. Applying goes through commands (one undo step).
 */
export function Presets({ initialTab = "devices" }: PresetsProps) {
  const devices = useStudio((s) => s.devices);
  const project = useStudio((s) => s.project);
  const selectedTrack = useStudio((s) => s.selectedTrack);
  const selectedDevice = useStudio((s) => s.selectedDevice);
  const setError = useStudio((s) => s.setError);

  const [tab, setTab] = useState<PresetTab>(initialTab);
  const [filter, setFilter] = useState<PresetFilter>(NO_FILTER);
  /** The user presets, chains and templates have been asked for once. */
  const [loaded, setLoaded] = useState(false);
  const [user, setUser] = useState<ListedUserPreset[]>([]);
  const [chains, setChains] = useState<ChainPreset[]>([]);
  const [templates, setTemplates] = useState<Template[]>([]);
  const [favourites, setFavourites] = useState<Set<string>>(new Set());
  const [cursor, setCursor] = useState<string | null>(null);
  const [dialog, setDialog] = useState<Omit<FormDialogProps, "onClose"> | null>(null);
  const [offline, setOffline] = useState<string | null>(null);
  const [audition, setAudition] = useState<{ name: string; analysis: Analysis | null; busy: boolean; revision?: number } | null>(null);
  const [applying, setApplying] = useState(false);
  const applyRunning = useRef(false);

  const reload = useCallback(async () => {
    const [p, c, t] = await Promise.allSettled([api.presets.list(), api.chains.list(), api.templates.list()]);
    setLoaded(true);
    if (p.status === "fulfilled") {
      setUser(p.value.presets ?? []);
      setFavourites(new Set(p.value.favourites ?? []));
    }
    if (c.status === "fulfilled") setChains(c.value);
    if (t.status === "fulfilled") setTemplates(t.value);
    const failed = [p, c, t].find((r) => r.status === "rejected") as PromiseRejectedResult | undefined;
    setOffline(failed ? `User presets unavailable: ${message(failed.reason)}` : null);
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  // Presets are files under the data dir, not project state: coming back to the window (after an
  // import from another tab, or after the studio wrote them) shows them without a reload.
  useEffect(() => {
    const again = () => void reload();
    const visible = () => document.visibilityState === "visible" && again();
    window.addEventListener("focus", again);
    document.addEventListener("visibilitychange", visible);
    return () => {
      window.removeEventListener("focus", again);
      document.removeEventListener("visibilitychange", visible);
    };
  }, [reload]);

  const target = useMemo(() => targetDevice(project, selectedTrack, selectedDevice), [project, selectedTrack, selectedDevice]);
  const track = project?.tracks.find((t) => t.id === selectedTrack) ?? null;

  const entries = useMemo(() => presetEntries(devices, user, favourites), [devices, user, favourites]);
  const shownPresets = useMemo(() => filterPresets(entries, filter), [entries, filter]);
  const shownChains = useMemo(() => filterChains(chains, favourites, filter), [chains, favourites, filter]);
  const shownTemplates = useMemo(() => templatesByGenre(templates, favourites, filter), [templates, favourites, filter]);

  const kinds = useMemo(() => distinct(entries.map((e) => e.kind)), [entries]);
  const categories = useMemo(() => {
    if (tab === "devices") return distinct(entries.map((e) => e.category));
    if (tab === "chains") return distinct(chains.map((c) => c.category));
    return distinct(templates.map((t) => t.genre || "My templates"));
  }, [tab, entries, chains, templates]);

  const kindName = (kind: string) => devices.find((d) => d.kind === kind)?.name ?? kind;
  const preset = tab === "devices" ? shownPresets.find((e) => e.key === cursor) ?? null : null;
  const chain = tab === "chains" ? shownChains.find((c) => chainKey(c.name) === cursor) ?? null : null;
  const template = tab === "templates" ? shownTemplates.flatMap(([, ts]) => ts).find((t) => templateKey(t.name) === cursor) ?? null : null;

  const patch = (p: Partial<PresetFilter>) => setFilter((f) => ({ ...f, ...p }));
  const switchTab = (t: PresetTab) => {
    setTab(t);
    setCursor(null);
    patch({ category: "" });
  };

  /** Calls the server, shows a failure in the studio's error toast, then reloads the lists. */
  const act = async (f: () => Promise<unknown>): Promise<boolean> => {
    try {
      await f();
      setError(null);
      return true;
    } catch (e) {
      setError(message(e));
      return false;
    } finally {
      void reload();
    }
  };

  const toggleFavourite = async (key: FavKey, on: boolean) => {
    const flip = (yes: boolean) =>
      setFavourites((s) => {
        const n = new Set(s);
        if (yes) n.add(key);
        else n.delete(key);
        return n;
      });
    flip(on);
    try {
      await api.presets.favourite(key, on);
    } catch (e) {
      flip(!on);
      setError(message(e));
    }
  };

  const appliesTo = (e: PresetEntry | null) => !!e && !!target && target.kind === e.kind;
  const canApply = (e: PresetEntry | null) => appliesTo(e) && !applying;

  const applyPreset = async (e: PresetEntry): Promise<boolean> => {
    if (!target || target.kind !== e.kind || applyRunning.current) return false;
    applyRunning.current = true;
    setApplying(true);
    try {
      if (e.source === "factory") {
        const params = presetParams(devices.find((d) => d.kind === e.kind), e.name);
        if (!params) return false;
        const done = await useStudio.getState().run({ type: "set_params", device: target.id, params });
        if (!done.length) return false;
      } else if (!(await act(() => api.presets.apply(target.id, e.name, e.kind)))) {
        return false;
      }
      useStudio.getState().note("preset_load", { device: target.id, kind: e.kind, preset: e.name, source: e.source });
      return true;
    } finally {
      applyRunning.current = false;
      setApplying(false);
    }
  };

  /** Arrow keys move the row cursor while the list is focused; Enter applies that row. */
  const onListKey = (e: React.KeyboardEvent) => {
    // Keys on a row's own controls (favourite star, rename, delete) are theirs: only handle
    // keys on the listbox itself, so Enter on a button there does not also apply the preset.
    if (e.target !== e.currentTarget) return;
    if (e.key === "Escape") {
      e.preventDefault();
      patch({ query: "" });
      return;
    }
    if (tab !== "devices" || !shownPresets.length) return;
    if (e.key === "Enter") {
      const p = shownPresets.find((x) => x.key === cursor);
      if (p) {
        e.preventDefault();
        void applyPreset(p);
      }
      return;
    }
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
    e.preventDefault();
    const at = shownPresets.findIndex((p) => p.key === cursor);
    let next = at;
    if (e.key === "Home") next = 0;
    else if (e.key === "End") next = shownPresets.length - 1;
    else if (e.key === "ArrowDown") next = at < 0 ? 0 : Math.min(shownPresets.length - 1, at + 1);
    else next = at < 0 ? shownPresets.length - 1 : Math.max(0, at - 1);
    setCursor(shownPresets[next].key);
  };

  /** Applies the preset (one undo step), plays a note through it and renders a few bars to show levels. */
  const auditionPreset = async (e: PresetEntry) => {
    if (!target || !project) return;
    const before = project.revision;
    if (!(await applyPreset(e))) return;
    useStudio.getState().note("preset_audition", { device: target.id, kind: e.kind, preset: e.name, source: e.source });
    // The apply is one undo step: Revert undoes it only while nothing else has changed since.
    setAudition({ name: e.name, analysis: null, busy: true, revision: before === undefined ? undefined : before + 1 });
    const owner = ownerOf(project, target.id);
    const t = project.tracks.find((x) => x.id === owner);
    if (t && t.kind === "instrument" && t.instrument) {
      api.audition(t.id, AUDITION_PITCH, true).catch(() => {});
      setTimeout(() => api.audition(t.id, AUDITION_PITCH, false).catch(() => {}), AUDITION_NOTE_MS);
    }
    const from = project.loop_region?.[0] ?? transportNow().position_beats;
    const seconds = (beatsPerBar(project.time_signature) * AUDITION_BARS * 60) / project.tempo_bpm;
    let analysis: Analysis | null = null;
    try {
      analysis = await api.render({ from_beats: from, seconds });
    } catch {
      // levels are a bonus; the preset is applied either way
    }
    setAudition((a) => (a && a.name === e.name ? { ...a, analysis, busy: false } : a));
  };

  const revertAudition = async () => {
    const st = useStudio.getState();
    const now = st.project?.revision;
    setAudition(null);
    if (!canRevertAudition(audition?.revision, now)) {
      st.setError("The project changed after the audition, so Revert would undo something else; use Undo instead.");
      return;
    }
    await st.undo();
  };

  const savePresetDialog = () => {
    if (!target) return;
    setDialog({
      title: `Save ${target.name} as preset`,
      submit: "Save",
      fields: [
        { id: "name", label: "Name", initial: "" },
        { id: "category", label: "Category", placeholder: "Bass, Pad, Lead..." },
        { id: "tags", label: "Tags", placeholder: "comma separated" },
        { id: "overwrite", label: "Replace a preset of the same name", type: "checkbox" },
      ],
      onSubmit: async (v) => {
        await api.presets.save({
          device: target.id,
          name: String(v.name).trim(),
          tags: parseTags(String(v.tags)),
          category: String(v.category).trim(),
          overwrite: !!v.overwrite,
        });
        await reload();
      },
    });
  };

  const saveChainDialog = () => {
    if (!track) return;
    setDialog({
      title: `Save the chain of ${track.name}`,
      submit: "Save",
      fields: [
        { id: "name", label: "Name", initial: track.name },
        { id: "category", label: "Category" },
        { id: "tags", label: "Tags", placeholder: "comma separated" },
        { id: "overwrite", label: "Replace a chain of the same name", type: "checkbox" },
      ],
      onSubmit: async (v) => {
        await api.chains.save({
          track: track.id,
          name: String(v.name).trim(),
          tags: parseTags(String(v.tags)),
          category: String(v.category).trim(),
          overwrite: !!v.overwrite,
        });
        await reload();
      },
    });
  };

  const saveTemplateDialog = () => {
    setDialog({
      title: "Save the project as a template",
      submit: "Save",
      fields: [
        { id: "name", label: "Name", initial: project?.name ?? "" },
        { id: "genre", label: "Genre", placeholder: "House, Techno..." },
        { id: "description", label: "Description", type: "textarea" },
        { id: "tags", label: "Tags", placeholder: "comma separated" },
        { id: "keep_clips", label: "Keep the clips (otherwise tracks, devices and mix only)", type: "checkbox" },
        { id: "overwrite", label: "Replace a template of the same name", type: "checkbox" },
      ],
      onSubmit: async (v) => {
        await api.templates.save({
          name: String(v.name).trim(),
          genre: String(v.genre).trim(),
          description: String(v.description).trim(),
          tags: parseTags(String(v.tags)),
          keep_clips: !!v.keep_clips,
          overwrite: !!v.overwrite,
        });
        await reload();
      },
    });
  };

  const renameDialog = (what: string, from: string, rename: (to: string) => Promise<unknown>) =>
    setDialog({
      title: `Rename ${what}`,
      submit: "Rename",
      fields: [{ id: "name", label: "Name", initial: from }],
      onSubmit: async (v) => {
        const to = String(v.name).trim();
        if (to !== from) await rename(to);
        setCursor(null);
        await reload();
      },
    });

  const remove = (what: string, name: string, del: () => Promise<unknown>) => {
    if (!confirm(`Delete the ${what} "${name}"? This cannot be undone.`)) return;
    setCursor(null);
    void act(del);
  };

  const newFromTemplate = (t: Template) => {
    if (!confirm(`Start a new project from "${t.name}"? It replaces the open project; unsaved changes are lost.`)) return;
    void act(async () => {
      await api.templates.new(t.name);
      useStudio.getState().note("template_new", { template: t.name });
    });
  };

  const star = (key: FavKey, on: boolean) => (
    <button
      className={`ps-star${on ? " is-on" : ""}`}
      title={on ? "Remove from favourites" : "Add to favourites"}
      aria-pressed={on}
      onClick={(ev) => {
        ev.stopPropagation();
        void toggleFavourite(key, !on);
      }}
    >
      {on ? "★" : "☆"}
    </button>
  );

  const userTools = (onRename: () => void, onDelete: () => void) => (
    <span className="ps-tools">
      <button className="icon-btn" title="Rename" onClick={(ev) => (ev.stopPropagation(), onRename())}>
        ✎
      </button>
      <button className="icon-btn" title="Delete" onClick={(ev) => (ev.stopPropagation(), onDelete())}>
        ✕
      </button>
    </span>
  );

  const tags = (ts: readonly string[]) => (
    <span className="ps-tags">
      {ts.map((t) => (
        <span key={t} className="ps-tag">
          {t}
        </span>
      ))}
    </span>
  );

  // Thousands of factory presets: the rows are built again only when the list, the cursor or the
  // device they would apply to changes, not on every edit of the project. Their handlers read
  // the latest closures through `live`, so a kept row never acts on an old project.
  /** Right-click on a device preset: apply, audition, favourite, and rename / delete your own. */
  const presetMenu = (ev: React.MouseEvent, e: PresetEntry) => {
    ev.preventDefault();
    setCursor(e.key);
    const user = e.source === "user";
    openContextMenu(
      ev.clientX,
      ev.clientY,
      presetRowMenu({
        primary: {
          label: target ? `Apply to ${target.name || target.kind}` : "Apply (select a device first)",
          disabled: !canApply(e),
          run: () => void applyPreset(e),
        },
        audition: { disabled: !canApply(e), run: () => void auditionPreset(e) },
        favourite: e.favourite,
        toggleFavourite: () => void toggleFavourite(e.key, !e.favourite),
        rename: user ? () => renameDialog("preset", e.name, (to: string) => api.presets.rename(e.kind, e.name, to)) : undefined,
        remove: user ? () => remove("preset", e.name, () => api.presets.delete(e.kind, e.name)) : undefined,
      }),
    );
  };
  const live = useRef({ setCursor, applyPreset, star, renameDialog, remove, tags, userTools, presetMenu });
  live.current = { setCursor, applyPreset, star, renameDialog, remove, tags, userTools, presetMenu };
  const targetKind = target?.kind ?? null;
  const deviceRows = useMemo(() => {
    const { star, tags, userTools } = live.current;
    const h = () => live.current;
    return shownPresets.map((e, i) => (
    <div
      key={`${e.source}:${e.key}`}
      id={`ps-opt-${i}`}
      role="option"
      aria-selected={cursor === e.key}
      className={`ps-row${cursor === e.key ? " is-cursor" : ""}${targetKind === e.kind ? " applies" : ""}`}
      onClick={() => h().setCursor(e.key)}
      onDoubleClick={() => void h().applyPreset(e)}
      onContextMenu={(ev) => h().presetMenu(ev, e)}
    >
      {star(e.key, e.favourite)}
      <span className="ps-name">{e.name}</span>
      {e.source === "user" && <span className="ps-badge">user</span>}
      <span className="ps-device">{e.device}</span>
      <span className="ps-cat">{e.category}</span>
      {tags(e.tags)}
      {e.source === "user" &&
        userTools(
          () => h().renameDialog("preset", e.name, (to: string) => api.presets.rename(e.kind, e.name, to)),
          () => h().remove("preset", e.name, () => api.presets.delete(e.kind, e.name)),
        )}
    </div>
    ));
  }, [shownPresets, cursor, targetKind]);

  const chainRows = shownChains.map((c) => {
    const key = chainKey(c.name);
    return (
      <div
        key={key}
        role="option"
        aria-selected={cursor === key}
        className={`ps-row${cursor === key ? " is-cursor" : ""}`}
        onClick={() => setCursor(key)}
        onDoubleClick={() => track && void act(() => api.chains.apply(track.id, c.name))}
        onContextMenu={(ev) => {
          ev.preventDefault();
          setCursor(key);
          openContextMenu(
            ev.clientX,
            ev.clientY,
            presetRowMenu({
              primary: {
                label: track ? `Apply chain to ${track.name}` : "Apply chain (select a track first)",
                disabled: !track,
                run: () => track && void act(() => api.chains.apply(track.id, c.name)),
              },
              favourite: c.favourite,
              toggleFavourite: () => void toggleFavourite(key, !c.favourite),
              rename: () => renameDialog("chain", c.name, (to) => api.chains.rename(c.name, to)),
              remove: () => remove("chain", c.name, () => api.chains.delete(c.name)),
            }),
          );
        }}
      >
        {star(key, c.favourite)}
        <span className="ps-name">{c.name}</span>
        <span className="ps-device">{chainSummary(c)}</span>
        <span className="ps-cat">{c.category}</span>
        {tags(c.tags ?? [])}
        {userTools(
          () => renameDialog("chain", c.name, (to) => api.chains.rename(c.name, to)),
          () => remove("chain", c.name, () => api.chains.delete(c.name)),
        )}
      </div>
    );
  });

  const templateRows = shownTemplates.map(([genre, ts]) => (
    <div key={genre} className="ps-group">
      <div className="ps-group-head">
        {genre} <span className="ps-count">{ts.length}</span>
      </div>
      {ts.map((t) => {
        const key = templateKey(t.name);
        return (
          <div
            key={key}
            role="option"
            aria-selected={cursor === key}
            className={`ps-row${cursor === key ? " is-cursor" : ""}`}
            onClick={() => setCursor(key)}
            onDoubleClick={() => newFromTemplate(t)}
            onContextMenu={(ev) => {
              ev.preventDefault();
              setCursor(key);
              openContextMenu(
                ev.clientX,
                ev.clientY,
                presetRowMenu({
                  primary: { label: "New project from this template…", run: () => newFromTemplate(t) },
                  favourite: t.favourite,
                  toggleFavourite: () => void toggleFavourite(key, !t.favourite),
                  rename: t.builtin ? undefined : () => renameDialog("template", t.name, (to) => api.templates.rename(t.name, to)),
                  remove: t.builtin ? undefined : () => remove("template", t.name, () => api.templates.delete(t.name)),
                }),
              );
            }}
            title={t.description}
          >
            {star(key, t.favourite)}
            <span className="ps-name">{t.name}</span>
            {!t.builtin && <span className="ps-badge">user</span>}
            <span className="ps-desc">{t.description}</span>
            {tags(t.tags ?? [])}
            {!t.builtin &&
              userTools(
                () => renameDialog("template", t.name, (to) => api.templates.rename(t.name, to)),
                () => remove("template", t.name, () => api.templates.delete(t.name)),
              )}
          </div>
        );
      })}
    </div>
  ));

  const rows = tab === "devices" ? deviceRows : tab === "chains" ? chainRows : templateRows;
  // The device list runs to thousands of rows (every factory preset): only a window of them is
  // in the page. Chains and templates are short (and grouped), so they render whole.
  const list = useRef<HTMLDivElement>(null);
  const win = useVirtualRows(list, tab === "devices" ? rows.length : 0, ROW_H);
  // Keep the keyboard-selected row in view as the cursor moves or the list is virtualised.
  useEffect(() => {
    if (tab !== "devices" || cursor === null) return;
    const i = shownPresets.findIndex((e) => e.key === cursor);
    const el = list.current;
    if (i < 0 || !el) return;
    const top = i * ROW_H;
    if (top < el.scrollTop) el.scrollTop = top;
    else if (top + ROW_H > el.scrollTop + el.clientHeight) el.scrollTop = top + ROW_H - el.clientHeight;
  }, [cursor, tab, shownPresets]);
  const shownRows =
    tab === "devices" ? (
      <>
        {win.before > 0 && <div className="ps-spacer-row" style={{ height: win.before }} aria-hidden />}
        {rows.slice(win.start, win.end)}
        {win.after > 0 && <div className="ps-spacer-row" style={{ height: win.after }} aria-hidden />}
      </>
    ) : (
      rows
    );
  // The option the keyboard cursor names, while it is rendered (the list is virtualised), so
  // the listbox announces it with focus still on itself.
  const cursorIndex = tab === "devices" && cursor !== null ? shownPresets.findIndex((e) => e.key === cursor) : -1;
  const activeOption =
    tab === "devices" && cursorIndex >= win.start && cursorIndex < win.end ? `ps-opt-${cursorIndex}` : undefined;

  return (
    <div className="panel ps">
      <div className="ps-bar">
        <Segmented value={TABS.indexOf(tab)} options={TAB_LABELS} label="Preset type" showLabel={false} onChange={(i) => switchTab(TABS[i])} />
        <input
          className="ps-search"
          type="search"
          placeholder="Search name, tags"
          aria-label="Search presets"
          value={filter.query}
          onChange={(e) => patch({ query: e.target.value })}
          onKeyDown={(e) => e.key === "Escape" && patch({ query: "" })}
        />
        {tab === "devices" && (
          <select aria-label="Device" value={filter.kind} onChange={(e) => patch({ kind: e.target.value })}>
            <option value="">All devices</option>
            {target && kinds.includes(target.kind) && <option value={target.kind}>Selected: {kindName(target.kind)}</option>}
            {kinds.map((k) => (
              <option key={k} value={k}>
                {kindName(k)}
              </option>
            ))}
          </select>
        )}
        <select aria-label={tab === "templates" ? "Genre" : "Category"} value={filter.category} onChange={(e) => patch({ category: e.target.value })}>
          <option value="">{tab === "templates" ? "All genres" : "All categories"}</option>
          {categories.map((c) => (
            <option key={c} value={c}>
              {c}
            </option>
          ))}
        </select>
        <button
          className="ps-fav-toggle"
          aria-pressed={filter.favouritesOnly}
          title="Favourites only"
          onClick={() => patch({ favouritesOnly: !filter.favouritesOnly })}
        >
          ★
        </button>
        <span className="ps-count">{tab === "devices" ? shownPresets.length : tab === "chains" ? shownChains.length : shownTemplates.reduce((n, [, ts]) => n + ts.length, 0)}</span>
      </div>

      {offline && <div className="ps-offline">{offline}</div>}

      <div
        className="ps-list"
        role="listbox"
        aria-label={TAB_LABELS[TABS.indexOf(tab)]}
        aria-activedescendant={activeOption}
        tabIndex={0}
        onKeyDown={onListKey}
        ref={list}
      >
        {rows.length ? (
          shownRows
        ) : !loaded && tab !== "devices" ? (
          <EmptyState loading title="Loading…" />
        ) : JSON.stringify(filter) !== JSON.stringify(NO_FILTER) ? (
          <EmptyState title="Nothing matches" hint="Nothing here fits the search and filters." actions={<button onClick={() => setFilter(NO_FILTER)}>Clear filters</button>} />
        ) : tab === "chains" ? (
          <EmptyState glyph="⧉" title="No chains yet" hint="Select a track and use Save track chain… below to keep its effects as a chain for other tracks." />
        ) : (
          <EmptyState title="Nothing here yet" />
        )}
      </div>

      {audition && (
        <div className="ps-audition">
          <span>
            Auditioning <b>{audition.name}</b>
          </span>
          <span className="ps-levels mono">
            {audition.busy ? "rendering..." : audition.analysis ? `peak ${db(audition.analysis.peak_db)} · rms ${db(audition.analysis.rms_db)}` : "no render"}
          </span>
          <span className="ps-spacer" />
          <button onClick={() => setAudition(null)}>Keep</button>
          <button title="Undo the preset" onClick={() => void revertAudition()}>
            Revert
          </button>
        </div>
      )}

      <div className="ps-foot">
        {tab === "devices" && (
          <>
            <span className="ps-target" title="Presets apply to the selected device, or the selected track's instrument">
              {target ? (
                <>
                  → <b>{target.name}</b> <span className="ps-dim">{kindName(target.kind)}</span>
                </>
              ) : (
                <span className="ps-dim">Select a device or track</span>
              )}
            </span>
            <span className="ps-spacer" />
            <button disabled={!canApply(preset)} aria-busy={applying} title={preset && !appliesTo(preset) ? `Select a ${kindName(preset.kind)} to apply it` : "Apply to the selected device"} onClick={() => preset && void applyPreset(preset)}>
              Apply
            </button>
            <button disabled={!canApply(preset)} title="Apply, play a note and render a few bars; Revert undoes it" onClick={() => preset && void auditionPreset(preset)}>
              Audition
            </button>
            <button disabled={!target} onClick={savePresetDialog}>
              Save device…
            </button>
          </>
        )}
        {tab === "chains" && (
          <>
            <span className="ps-target">{track ? <>→ <b>{track.name}</b></> : <span className="ps-dim">Select a track</span>}</span>
            <span className="ps-spacer" />
            <button disabled={!chain || !track} onClick={() => chain && track && void act(() => api.chains.apply(track.id, chain.name))}>
              Apply
            </button>
            <button disabled={!track} onClick={saveChainDialog}>
              Save track chain…
            </button>
          </>
        )}
        {tab === "templates" && (
          <>
            <span className="ps-spacer" />
            <button disabled={!template} onClick={() => template && newFromTemplate(template)}>
              New from template
            </button>
            <button disabled={!project} onClick={saveTemplateDialog}>
              Save project as template…
            </button>
          </>
        )}
      </div>

      {dialog && <FormDialog {...dialog} onClose={() => setDialog(null)} />}
    </div>
  );
}

export default Presets;
