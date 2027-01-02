import { sigAt } from "../../lib/meter";
import { noteMenu, type NoteActions, type TimeOp } from "./menus";
import { openContextMenu } from "../../overlays/ContextMenu";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Clip, Id, Note, NoteSpec } from "../../api/types";
import { onFrame } from "../../components";
import { savedViewKey } from "./viewMemory";
import { ghostSources, ghostsFrom, parseGhostSource } from "./ghosts";
import { applyFunction, chordPitches, glue, invertSelection, isReshape, reshape, selectPitch, velocityRamp, type NoteEdit, type NoteFunction } from "./tools";
import { describeChords, snapToScale, transposeInScale } from "./harmony";
import { useShortcuts } from "../../shortcuts";
import { bindKeys, PIANOROLL_KEYS } from "../../shortcuts/keymap";
import { currentBeat, useStudio } from "../../store";
import { tempoAt } from "../Transport/clock";
import { nothingPicked, type EditKey } from "../../lib/nothingPicked";
import { copied } from "../../lib/copied";
import { glideX } from "../../lib/frameWrite";
import { useEdgeScroll } from "../../lib/edgeScroll";
import { draw, readPalette, type Palette } from "./draw";
import * as g from "./geometry";
import { Toolbar, type Tool } from "./Toolbar";
import { applyLength } from "./lengths";
import { firstView, fitView, followMove, KEY_H } from "./fit";
import { loadKept, saveKept } from "./prefs";
import { CHORD_STRIP_H } from "./drawChords";
import { insertSpace, removeSpace, repeatToFill } from "./timeOps";
import { loopSpan, toggleLoop } from "./loopRange";
import { selectBy } from "./selectBy";
import { stepLength, stepVelocity, walkSelection } from "./keyEdit";
import { drumName, isDrumKind } from "./drummap";
import { drumRows, foldRows, pitchAtRow, rowOf, sameRows, shiftRows, type RowMap } from "./rows";
import { detectKey } from "./keyDetect";
import { ArpButton } from "./ArpButton";
import { StrumButton } from "./StrumButton";
import { AutomationLane } from "./AutomationLane";
import { transformArgs, type Transform } from "./transforms";
import { api } from "../../api/client";
import { chordTrack, chordTrackText } from "./chordTrack";
import { HumanizeDialog, QuantizeDialog, type NoteDialogKind } from "./NoteDialogs";
import { actsOnNotes, cursorOf, rollHint } from "./toolset";
import { extendStroke, paintedNotes, paintSpacing, startStroke, type Stroke } from "./paint";
import { cutCommands, muteCommands, nextTouching, notesAlong, sliceAlong, sliceNote, toggleMuted, yToQ, type Cut } from "./cutting";
import { ControllerStrip, DEFAULT_LANE_PREFS, laneRoom, LaneSelect, type LanePrefs } from "./ControllerStrip";
import { StepInput } from "./StepInput";
import { keyHold } from "./keyHold";
import "./pianoroll.css";
import { AudioClipEditor } from "../AudioClip";
import { EmptyState, type EmptyStateProps } from "../../components/EmptyState";
import type { Command } from "../../api/types";
import { toast } from "../../overlays/toasts";
import { grownLength, nextClipStart } from "./grow";

/** How long a gesture's audition note sounds, and the least gap between two of one pitch (ms). */
const AUDITION_MS = 220;
const AUDITION_GAP = 100;

/** Editor settings that outlive switching clips; most of them outlive the page too (prefs.ts). */
interface Prefs {
  tool: Tool;
  snap: number;
  root: number;
  scale: string;
  /** Chord the draw tool stamps ("Note" = single notes). */
  chord: string;
  ghosts: boolean;
  /** Show only the rows of the pitches the clip uses. */
  fold: boolean;
  /** Drum map mode (GM names, kit rows, hits); null follows the track's instrument. */
  drums: boolean | null;
  /** Where ghosts come from: "track", "all" or a track id (see ghosts.ts). */
  ghostSource: string;
  /** Name the chords along the top of the grid. */
  chords: boolean;
  /** Scroll with the playhead while playing. */
  follow: boolean;
  /** Keep drawn and moved notes on the scale. */
  lock: boolean;
  /** Quantise strength, 0..1 (1 = plain quantise). */
  qStrength: number;
  /** Quantise swing, 0..0.75 of a grid step on the off-beats. */
  qSwing: number;
  /** The controller lane under the velocity lane (ControllerStrip.tsx). */
  lanes: LanePrefs;
}

/** The piano roll for the selected MIDI clip. */
export function PianoRoll() {
  const project = useStudio((s) => s.project);
  const selectedClip = useStudio((s) => s.selectedClip);
  const [prefs, setPrefs] = useState<Prefs>(() => ({ tool: "draw", drums: null, lanes: DEFAULT_LANE_PREFS, ...loadKept() }));
  useEffect(() => saveKept(prefs), [prefs]);

  if (!project) return <Hint loading title="Connecting to the studio…" />;
  const clip = project.clips.find((c) => c.id === selectedClip);
  if (!clip) return <Hint glyph="♪" title="No clip open" hint="Double-click a clip in the playlist to edit its notes or audio here." />;
  if (clip.content.type !== "midi") return <AudioClipEditor key={clip.id} clip={clip} />;
  return <Editor key={clip.id} clip={clip} prefs={prefs} setPrefs={(p) => setPrefs((x) => ({ ...x, ...p }))} />;
}

function Hint(props: EmptyStateProps) {
  return (
    <div className="panel pianoroll">
      <EmptyState {...props} />
    </div>
  );
}

type DragKind = "move" | "copy" | "resize" | "draw" | "marquee" | "velocity" | "ramp" | "clipEnd" | "cursor" | "key" | "pan" | "paint" | "slice" | "glue" | "mute";

interface Drag {
  kind: DragKind;
  x: number;
  y: number;
  moved: boolean;
  anchor: Note | null;
  originals: Note[];
  /** The latest preview of the gesture (what pointer-up commits). */
  preview: Note[];
  base: Set<Id>;
  scroll: { beat: number; top: number };
  lastPitch: number;
  /** The paint tool's stamps so far. */
  stroke?: Stroke;
  /** The glue and mute tools: the notes passed over so far, and the pointer's last point. */
  trail?: Note[];
  last?: { x: number; y: number };
}

/** Copied notes, starts relative to the earliest one. Shared by every clip. */
let clipboard: NoteSpec[] = [];

const tidy = (b: number) => Math.round(b * 1e6) / 1e6;
const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
const spec = (n: Note): NoteSpec => ({ pitch: n.pitch, start: n.start, length: n.length, velocity: n.velocity });
/** A drawn or copied note's id until the studio gives it one (copies count down from it). */
const DRAFT = -1;

/**
 * Each clip's scroll and zoom, kept while the editor is unmounted (the bottom area renders only the
 * shown tab), so switching away and back does not reset them.
 */
const savedViews = new Map<string, { view: g.View; centred: boolean }>();


function Editor({ clip, prefs, setPrefs }: { clip: Clip; prefs: Prefs; setPrefs: (p: Partial<Prefs>) => void }) {
  const project = useStudio((s) => s.project)!;
  const run = useStudio((s) => s.run);
  const playing = useStudio((s) => s.transport.playing);
  // Only while stopped: a playing transport's reports (~30 a second) must not re-render the editor.
  const position = useStudio((s) => (s.transport.playing ? 0 : s.transport.position_beats));
  const notes = clip.content.type === "midi" ? clip.content.notes : [];
  const track = project.tracks.find((t) => t.id === clip.track);
  const color = track?.color ?? "#4ea1d3";
  // The meter where the clip is: after a change to 3/4 its bars have three beats.
  const ts = sigAt(project, clip.start);
  const bar = g.barBeats(ts);
  const grid = g.gridOf(prefs.snap, ts);

  const root = useRef<HTMLDivElement>(null);
  const wrap = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const palette = useRef<Palette | null>(null);
  const drag = useRef<Drag | null>(null);
  const holdTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const lastLength = useRef(1);
  const lastVelocity = useRef(0.8);
  const memKey = savedViewKey(project.name, clip);
  const centred = useRef(savedViews.get(memKey)?.centred ?? false);

  const [view, setView] = useState<g.View>(
    () => savedViews.get(memKey)?.view ?? { beatPx: 64, keyH: 12, scrollBeat: 0, topPitch: 84, width: 0, height: 0 },
  );
  const [selected, setSelected] = useState<Set<Id>>(() => new Set());
  /** Notes being dragged or just committed, by id, shown over the clip's own. */
  const [overlay, setOverlay] = useState<Map<Id, Note> | null>(null);
  const [marquee, setMarquee] = useState<g.Rect | null>(null);
  /** The velocity lane's ramp line while drawing it. */
  const [rampLine, setRampLine] = useState<g.Rect | null>(null);
  const [cursor, setCursor] = useState(0);
  const [lengthPreview, setLengthPreview] = useState<number | null>(null);
  const [pressedKey, setPressedKey] = useState<number | null>(null);
  const [hoverPitch, setHoverPitch] = useState<number | null>(null);
  /** The open Quantise / Humanise dialog and the notes it edits. */
  const [dialog, setDialog] = useState<{ kind: NoteDialogKind; targets: Note[] } | null>(null);

  const shown = useMemo(() => {
    if (!overlay) return notes;
    const out = notes.map((n) => overlay.get(n.id) ?? n);
    for (const n of overlay.values()) if (n.id < 0) out.push(n);
    return out;
  }, [notes, overlay]);
  /**
   * `shown` for drawing, split into the notes the overlay leaves alone and the overlay's own (see
   * `Scene.layers`). The first part is reused while the overlay keeps the same ids, i.e. a drag.
   */
  const still = useRef<{ notes: readonly Note[]; ids: Set<Id>; present: Set<Id>; notesLeft: Note[] } | null>(null);
  const layers = useMemo(() => {
    if (!overlay) return null;
    const prev = still.current;
    if (!prev || prev.notes !== notes || prev.ids.size !== overlay.size || [...overlay.keys()].some((id) => !prev.ids.has(id))) {
      const ids = new Set(overlay.keys());
      still.current = {
        notes,
        ids,
        present: new Set(notes.filter((n) => ids.has(n.id)).map((n) => n.id)),
        notesLeft: notes.filter((n) => !ids.has(n.id)),
      };
    }
    const { present, notesLeft } = still.current!;
    return { still: notesLeft, moving: [...overlay.values()].filter((n) => n.id < 0 || present.has(n.id)) };
  }, [notes, overlay]);
  const clipLength = lengthPreview ?? clip.length;
  const ghosts = useMemo(
    () => (prefs.ghosts ? ghostsFrom(project, clip, parseGhostSource(prefs.ghostSource, project)) : []),
    [prefs.ghosts, prefs.ghostSource, project, clip],
  );

  // ---- Folded rows (fold and drum map): the clip's pitches, plus the ones being drawn or moved ----
  const drumsAuto = isDrumKind(track?.instrument?.kind);
  const drums = prefs.drums ?? drumsAuto;
  // A kit's pitches are its pieces: a kick and a snare together spell no chord.
  const chordsOn = prefs.chords && !drums;
  const chordSpans = useMemo(() => (chordsOn ? chordTrack(notes, clip.length) : null), [chordsOn, notes, clip.length]);
  /** What the chord names cover of the grid's top. */
  const strip = chordSpans?.some((c) => c.name) ? CHORD_STRIP_H : 0;
  const lastRows = useRef<RowMap | null>(null);
  const rows = useMemo(() => {
    if (!prefs.fold && !drums) return (lastRows.current = null);
    const pitches = [...notes.map((n) => n.pitch), ...shown.map((n) => n.pitch)];
    const next = drums ? drumRows(pitches) : foldRows(pitches);
    return (lastRows.current = sameRows(lastRows.current, next) ? lastRows.current : next);
  }, [prefs.fold, drums, notes, shown]);
  // Fold on: the top row at the top. Rows changing: the row at the top stays there. Off: back to pitches.
  useLayoutEffect(() => {
    setView((v) => {
      if (v.rows === rows && !!v.drums === drums) return v;
      const frac = v.topPitch - Math.floor(v.topPitch);
      let topPitch = v.topPitch;
      if (rows && v.rows) {
        const r = rowOf(rows, pitchAtRow(v.rows, Math.floor(v.topPitch)));
        topPitch = Number.isNaN(r) ? rows.pitches.length - 1 : r + frac;
      } else if (rows) topPitch = rows.pitches.length - 1;
      else if (v.rows) topPitch = pitchAtRow(v.rows, Math.floor(v.topPitch)) + frac;
      return g.clampView({ ...v, rows, drums, topPitch });
    });
  }, [rows, drums]);

  // The studio's new notes replace the held preview once they include it (a project for an
  // earlier edit can arrive after the preview of the next); vanished notes leave the selection.
  useEffect(() => {
    if (!drag.current) setOverlay((o) => (o && !g.overlayCaughtUp(o, notes) ? o : null));
    setSelected((s) => {
      const ids = new Set(notes.map((n) => n.id));
      return [...s].every((id) => ids.has(id)) ? s : new Set([...s].filter((id) => ids.has(id)));
    });
  }, [notes]);
  useEffect(() => setLengthPreview(null), [clip.length]);
  useEffect(() => () => clearTimeout(holdTimer.current), []);

  /** Keeps the committed preview up until the studio answers (or a moment passes). */
  const hold = () => {
    clearTimeout(holdTimer.current);
    holdTimer.current = setTimeout(() => setOverlay(null), 1500);
  };

  // The keyboard column sounds the key the pointer holds on the clip's track (see keyHold).
  const keys = useMemo(
    () => keyHold((pitch, on) => {
      if (track) api.audition(track.id, pitch, on).catch(() => {});
    }),
    [track?.id],
  );
  useEffect(() => () => keys.release(), [keys]);

  // A gesture (placing, moving, previewing a note) sounds the note briefly on the clip's track;
  // the studio logs it as a taste event. A pitch sounds at most once every AUDITION_GAP ms.
  const lastAudition = useRef(new Map<number, number>());
  const audition = (pitch: number, velocity = 0.8) => {
    if (!track) return;
    const now = performance.now();
    if (now - (lastAudition.current.get(pitch) ?? -Infinity) < AUDITION_GAP) return;
    lastAudition.current.set(pitch, now);
    const id = track.id;
    api.audition(id, pitch, true, velocity).catch(() => {});
    setTimeout(() => api.audition(id, pitch, false).catch(() => {}), AUDITION_MS);
  };

  // ---- Size, first centring ----
  // In a short roll an open controller or automation lane takes the velocity lane's place, so the notes stay in
  // sight: the canvas is then taller than its box by the lane that is out of sight below.
  const [rollHeight, setRollHeight] = useState(0);
  const [automation, setAutomation] = useState(false);
  const room = laneRoom(rollHeight, prefs.lanes, automation);
  const velocityHidden = useRef(0);
  useLayoutEffect(() => {
    const el = wrap.current;
    velocityHidden.current = room.velocity ? 0 : g.VEL_H;
    if (el?.clientHeight) setView((v) => g.clampView({ ...v, height: el.clientHeight + velocityHidden.current }));
  }, [room.velocity]);
  useLayoutEffect(() => {
    const el = wrap.current;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      const width = el.clientWidth;
      const height = el.clientHeight + velocityHidden.current;
      setAutomation(!!el.parentElement?.querySelector(".pr-auto-lane"));
      setRollHeight(el.clientHeight + (el.parentElement?.querySelector(".pr-cc-wrap")?.clientHeight ?? 0));
      setView((v) => {
        let next = { ...v, width, height };
        if (!centred.current && width > 0 && height > 0) {
          centred.current = true;
          next = firstView(next, notes, Math.max(clip.length, bar), strip);
        }
        return g.clampView(next);
      });
    });
    ro.observe(el);
    return () => ro.disconnect();
    // Mount only: later sizes keep the user's scroll and zoom.
  }, []);

  // ---- Paint ----
  const paint = () => {
    const cv = canvas.current;
    if (!cv || view.width === 0 || view.height === 0) return;
    const dpr = window.devicePixelRatio || 1;
    const w = Math.round(view.width * dpr);
    const h = Math.round(view.height * dpr);
    if (cv.width !== w || cv.height !== h) {
      cv.width = w;
      cv.height = h;
    }
    const ctx = cv.getContext("2d");
    if (!ctx) return;
    palette.current ??= readPalette(cv);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    const beat = (playing ? currentBeat() : position) - clip.start;
    draw(
      ctx,
      {
        view,
        notes: shown,
        ghosts,
        chords: chordSpans,
        selected,
        color,
        clipLength,
        velocityLabel: prefs.lanes.lane !== "velocity",
        grid,
        bar,
        scaleRoot: prefs.root,
        scale: prefs.scale,
        marquee,
        rampLine,
        cursor,
        pressedKey,
        hoverPitch,
        playhead: !playing && beat >= 0 && beat <= clipLength ? beat : null,
        layers,
        loop: project.loop_region ? [project.loop_region[0] - clip.start, project.loop_region[1] - clip.start] : null,
      },
      palette.current,
    );
  };
  const paintRef = useRef(paint);
  paintRef.current = paint;
  useLayoutEffect(() => paint());
  // Page along with the playhead while playing.
  const follow = () => {
    if (!prefs.follow || view.width === 0) return;
    const beat = currentBeat() - clip.start;
    // Past the clip there is nothing to follow to: its notes stay in sight.
    if (beat < 0 || beat > clipLength) return;
    const x = g.beatToX(beat, view);
    if (x > view.width - 24 || x < g.KEYS_W) {
      setView((v) => g.clampView({ ...v, scrollBeat: beat - 16 / v.beatPx }));
    }
  };
  // What was just played in, recorded or stepped, comes into view when it landed out of sight
  // (higher than the rows showing, say).
  const bringIntoView = (played: readonly Note[], frame: (v: g.View) => g.View) => {
    const seen = (n: Note) => {
      const y = g.pitchToY(n.pitch, view);
      const x = g.beatToX(n.start, view);
      return y >= g.RULER_H + strip && y + view.keyH <= g.gridBottom(view) && x >= g.KEYS_W && x < view.width;
    };
    if (!played.every(seen)) setView((v) => g.clampView(frame(v)));
  };
  // The selected notes moved as one (keys, a typed pitch, an undo) stay in sight.
  const placed = useRef<readonly Note[]>([]);
  useEffect(() => {
    const was = placed.current;
    const now = notes.filter((n) => selected.has(n.id));
    placed.current = now;
    const from = new Map(was.map((n) => [n.id, n]));
    const first = now[0] && from.get(now[0].id);
    if (!first || now.length !== was.length || drag.current) return;
    const [dp, dt] = [now[0].pitch - first.pitch, now[0].start - first.start];
    if (!dp && !dt) return;
    const together = now.every((n) => {
      const o = from.get(n.id);
      return o && n.pitch - o.pitch === dp && Math.abs(n.start - o.start - dt) < 1e-6;
    });
    if (together) setView((v) => g.clampView(followMove(v, was, dp, dt, strip)));
  }, [notes, selected]);
  const stepped = useRef<readonly Id[]>([]);
  useEffect(() => {
    const fresh = notes.filter((n) => stepped.current.includes(n.id));
    if (!fresh.length) return;
    stepped.current = [];
    // The whole clip stays across: closer in, the next steps would run off the edge.
    bringIntoView(fresh, (v) => firstView(v, notes, clipLength, strip));
  }, [notes, selected]);
  const recording = useStudio((s) => s.io?.state === "recording");
  const beforeTake = useRef<Set<Id> | null>(null);
  useEffect(() => {
    if (recording) {
      beforeTake.current = new Set(notes.map((n) => n.id));
      return;
    }
    const before = beforeTake.current;
    const fresh = before ? notes.filter((n) => !before.has(n.id)) : [];
    if (!fresh.length) return;
    beforeTake.current = null;
    bringIntoView(fresh, (v) => fitView(v, notes, clipLength, grid || 0.25, strip));
  }, [recording, notes]);
  const followRef = useRef(follow);
  followRef.current = follow;
  // While playing, the playhead is an element over the grid that glides on the compositor: the
  // canvas is not repainted for it at all, only when the view pages along (follow) or the notes
  // change. Stopped, the canvas draws it where the transport rests.
  const viewNow = useRef({ view, start: clip.start, length: clipLength });
  viewNow.current = { view, start: clip.start, length: clipLength };
  useEffect(
    () => () => {
      savedViews.set(memKey, { view: viewNow.current.view, centred: centred.current });
    },
    [memKey],
  );
  const head = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!playing) return undefined;
    return onFrame(() => {
      followRef.current();
      const { view: v, start, length } = viewNow.current;
      const beat = currentBeat() - start;
      const song = useStudio.getState().project;
      const bpm = tempoAt(beat + start, song?.tempo_bpm ?? 120, song?.tempo_changes);
      // In the head's own box, which starts at the grid's left edge and clips at its right.
      const x = g.beatToX(beat, v) - g.KEYS_W;
      const end = Math.min(v.width - g.KEYS_W, g.beatToX(length, v) - g.KEYS_W);
      glideX(head.current, beat < 0 ? -2 : x, (bpm / 60_000) * v.beatPx, end);
    }, canvas.current);
  }, [playing]);

  // ---- Wheel: scroll, Shift horizontal, Ctrl zoom time, Alt zoom pitch ----
  useEffect(() => {
    const cv = canvas.current;
    if (!cv) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const r = cv.getBoundingClientRect();
      const x = e.clientX - r.left;
      const y = e.clientY - r.top;
      const unit = e.deltaMode === 1 ? 16 : 1;
      const dy = e.deltaY * unit;
      const dx = e.deltaX * unit;
      setView((v) => {
        if (e.ctrlKey || e.metaKey) {
          const beat = g.xToBeat(Math.max(x, g.KEYS_W), v);
          const beatPx = clamp(v.beatPx * Math.exp(-dy * 0.0015), 6, 960);
          return g.clampView({ ...v, beatPx, scrollBeat: beat - (Math.max(x, g.KEYS_W) - g.KEYS_W) / beatPx });
        }
        if (e.altKey) {
          const pitchAt = v.topPitch - (y - g.RULER_H) / v.keyH;
          const keyH = clamp(v.keyH * Math.exp(-dy * 0.0015), KEY_H[0], KEY_H[1]);
          return g.clampView({ ...v, keyH, topPitch: pitchAt + (y - g.RULER_H) / keyH });
        }
        if (e.shiftKey) return g.clampView({ ...v, scrollBeat: v.scrollBeat + (dy || dx) / v.beatPx });
        return g.clampView({ ...v, scrollBeat: v.scrollBeat + dx / v.beatPx, topPitch: v.topPitch - dy / v.keyH });
      });
    };
    cv.addEventListener("wheel", onWheel, { passive: false });
    return () => cv.removeEventListener("wheel", onWheel);
  }, []);

  // ---- Edits (each one run call = one undo step) ----
  const selectedNotes = () => shown.filter((n) => selected.has(n.id));
  /** The selection's first note (earliest, lowest): what the inspector shows. */
  const inspected = shown
    .filter((n) => selected.has(n.id))
    .sort((a, b) => a.start - b.start || a.pitch - b.pitch)[0];
  const chordName = drums ? "" : describeChords(shown.filter((n) => selected.has(n.id)));

  const addNotes = async (specs: NoteSpec[], ...more: Command[]) => {
    if (!specs.length) return;
    const before = selected;
    const created = await run({ type: "add_notes", clip: clip.id, notes: specs }, ...more);
    // The new notes become the selection, unless the selection changed while the reply was on
    // its way (Ctrl+A right after Ctrl+D): a late reply must not undo what was chosen since.
    if (created[0]?.length) setSelected((s) => (s === before ? new Set(created[0]) : s));
  };

  /**
   * Adds copies and shows them. Past the clip's end nothing plays, so the clip grows to hold them, as
   * it does for an inserted bar and for step input; where another clip follows, that is asked.
   */
  const addCopies = (specs: NoteSpec[]) => {
    const start = Math.min(...specs.map((n) => n.start));
    const length = grownLength(specs, clipLength, bar);
    const room = nextClipStart(project?.clips ?? [], clip) - clip.start;
    const grow: Command = { type: "resize_clip", clip: clip.id, length };
    const past = length > clipLength;
    const fits = length <= room + 1e-9;
    void addNotes(specs, ...(past && fits ? [grow] : []));
    if (past && !fits) toast("The copies are after the clip's end, where the next clip starts: they do not sound", "info", { label: "Lengthen the clip", run: () => void run(grow) });
    setView((v) => {
      const across = (v.width - g.KEYS_W) / v.beatPx;
      return start < v.scrollBeat || start > v.scrollBeat + across * 0.9 ? g.clampView({ ...v, scrollBeat: Math.max(0, start - across / 4) }) : v;
    });
  };

  const updateNotes = (before: Note[], after: Note[]) => {
    const cmds = g.noteUpdates(clip.id, before, after);
    if (!cmds.length) {
      setOverlay(null);
      return;
    }
    setOverlay(new Map(after.map((n) => [n.id, n])));
    hold();
    void run(...cmds);
  };

  const removeNotes = (ids: Id[]) => {
    if (!ids.length) return;
    void run({ type: "remove_notes", clip: clip.id, notes: ids });
    setSelected((s) => new Set([...s].filter((id) => !ids.includes(id))));
  };

  const locked = prefs.lock && prefs.scale !== "Chromatic";
  const onScale = (p: number) => (locked ? snapToScale(p, prefs.root, prefs.scale) : p);

  /** Arrow keys: semitones, or scale steps when locked (octaves stay octaves). */
  const step = (delta: number) => {
    if (view.rows) return stepRows(delta);
    if (!locked || Math.abs(delta) === 12) return transpose(delta);
    const sel = selectedNotes();
    const after = transposeInScale(sel, delta, prefs.root, prefs.scale);
    if (!after || !sel.length) return;
    updateNotes(sel, after);
    if (sel.length === 1) audition(after[0].pitch, sel[0].velocity);
  };

  /** Folded: arrow keys move the selection between shown rows. */
  const stepRows = (delta: number) => {
    const sel = selectedNotes();
    if (!sel.length || !view.rows) return;
    const after = shiftRows(sel, delta, view.rows);
    updateNotes(sel, after);
    if (sel.length === 1 && after[0].pitch !== sel[0].pitch) audition(after[0].pitch, sel[0].velocity);
  };

  const transpose = (delta: number) => {
    const sel = selectedNotes();
    const dp = g.clampTranspose(sel, delta);
    if (!dp) return;
    updateNotes(sel, sel.map((n) => ({ ...n, pitch: n.pitch + dp })));
    if (sel.length === 1) audition(sel[0].pitch + dp, sel[0].velocity);
  };

  const nudge = (dir: number, fine = false) => {
    const sel = selectedNotes();
    // A tick: 1/960 beat, the finest step MIDI files keep.
    const dt = g.clampShift(sel, dir * (fine ? 1 / 960 : grid || 0.25));
    if (dt) updateNotes(sel, sel.map((n) => ({ ...n, start: tidy(n.start + dt) })));
  };

  const lengthen = (dir: number) => {
    const sel = selectedNotes();
    if (sel.length) updateNotes(sel, stepLength(sel, dir * (grid || 0.25), grid || 0.25));
  };
  const louder = (delta: number) => {
    const sel = selectedNotes();
    if (sel.length) updateNotes(sel, stepVelocity(sel, delta));
  };
  /** The selection moves to the next (or previous) note in time; it is heard. */
  const walk = (dir: 1 | -1) => {
    const id = walkSelection(shown, selected, dir);
    if (id === null) return;
    setSelected(new Set([id]));
    const n = shown.find((x) => x.id === id);
    if (n) audition(n.pitch, n.velocity);
  };

  const doQuantise = (ends: boolean) => {
    const targets = selected.size ? selectedNotes() : shown;
    const q = g.quantise(targets, grid || 0.25, ends, { strength: prefs.qStrength, swing: prefs.qSwing, bar });
    if (q.length) updateNotes(targets.filter((n) => q.some((x) => x.id === n.id)), q);
  };

  const openDialog = (kind: NoteDialogKind) => {
    const targets = selected.size ? selectedNotes() : shown;
    if (targets.length) setDialog({ kind, targets });
  };
  const closeDialog = () => {
    setDialog(null);
    root.current?.focus({ preventScroll: true });
  };
  const dialogProps = dialog && {
    targets: dialog.targets,
    onPreview: (after: Note[] | null) => setOverlay(after?.length ? new Map(after.map((n) => [n.id, n])) : null),
    onApply: (after: Note[]) => {
      updateNotes(dialog.targets, after);
      closeDialog();
    },
    onClose: closeDialog,
  };

  const runFunction = (fn: NoteFunction) => {
    const targets = selected.size ? selectedNotes() : shown;
    if (!targets.length) return;
    if (isReshape(fn)) return void runReshape(targets, fn);
    updateNotes(targets, applyFunction(fn, targets, { root: prefs.root, scale: prefs.scale, grid }));
  };

  /** Glue / Chop: updates, removals and additions in one run call (one undo step). */
  const runReshape = (targets: Note[], fn: "Glue" | "Chop") => runEdit(targets, reshape(fn, targets, grid));

  /** A reshape's updates, removals and additions in one run call (one undo step). */
  const runEdit = async (targets: Note[], edit: NoteEdit) => {
    const cmds = g.noteUpdates(clip.id, targets, edit.update);
    if (edit.remove.length) cmds.push({ type: "remove_notes", clip: clip.id, notes: edit.remove });
    if (edit.add.length) cmds.push({ type: "add_notes", clip: clip.id, notes: edit.add });
    if (!cmds.length) return;
    const before = selected;
    const created = await run(...cmds);
    // Keep the edited notes selected (the glued-away ones are gone, the new pieces join).
    const keep = targets.map((n) => n.id).filter((id) => !edit.remove.includes(id));
    const added = edit.add.length ? (created[created.length - 1] ?? []) : [];
    if (before.size) setSelected((s) => (s === before ? new Set([...keep, ...added]) : s));
  };

  /** The scissors' cuts in one run call; a cut muted note's new piece is muted after it. */
  const runCuts = async (cuts: Cut[]) => {
    const cmds = cutCommands(clip.id, cuts);
    if (!cmds.length) return;
    const created = await run(...cmds);
    const pieces = (created[created.length - 1] ?? []).filter((_, i) => cuts[i]?.muted);
    if (pieces.length) void run({ type: "set_notes_muted", clip: clip.id, notes: pieces, muted: true });
  };

  /** Mutes the selection, or unmutes it when every selected note is muted already. */
  const toggleSelectionMuted = () => {
    const sel = selectedNotes();
    if (!sel.length) return;
    const muted = !sel.every((n) => n.muted);
    void run({ type: "set_notes_muted", clip: clip.id, notes: sel.map((n) => n.id), muted });
  };

  /** The inspector edits the selection: pitch and start move it, length and velocity set it. */
  const inspect = (field: "pitch" | "start" | "length" | "velocity", value: number) => {
    const sel = selectedNotes();
    const first = inspected;
    if (!sel.length || !first) return;
    if (field === "pitch") return transpose(value - first.pitch);
    if (field === "start") {
      const dt = g.clampShift(sel, value - first.start);
      return updateNotes(sel, sel.map((n) => ({ ...n, start: tidy(n.start + dt) })));
    }
    updateNotes(sel, sel.map((n) => ({ ...n, [field]: value })));
  };

  const copy = () => {
    const sel = selectedNotes();
    if (!sel.length) return false;
    const s0 = g.startOf(sel);
    clipboard = sel.map((n) => ({ ...spec(n), start: tidy(n.start - s0) }));
    copied.notes = clipboard.length;
    return true;
  };

  const paste = () => {
    if (!clipboard.length) return;
    const span = clipboard.reduce((e, n) => Math.max(e, n.start + n.length), 0);
    addCopies(clipboard.map((n) => ({ ...n, start: tidy(cursor + n.start) })));
    setCursor(tidy(cursor + span));
  };

  const duplicate = () => {
    const sel = selectedNotes();
    if (!sel.length) return;
    const span = g.endOf(sel) - g.startOf(sel);
    const step = grid > 0 ? Math.max(grid, Math.ceil(span / grid - 1e-9) * grid) : span;
    addCopies(sel.map((n) => ({ ...spec(n), start: tidy(n.start + step) })));
  };

  /** A Time submenu entry, as one run (one undo step); a fill or insert grows the clip if needed. */
  const runTime = async (op: TimeOp) => {
    const step = grid > 0 ? grid : 0.25;
    if (op === "fill") {
      const pattern = selected.size ? selectedNotes() : notes;
      const add = repeatToFill(pattern, clipLength, grid);
      if (add.length) await addNotes(add);
      return;
    }
    const beats = op === "insertBar" || op === "removeBar" ? bar : step;
    const edit = op.startsWith("insert") ? insertSpace(notes, cursor, beats) : removeSpace(notes, cursor, beats);
    const cmds = g.noteUpdates(clip.id, notes, edit.update);
    if (edit.remove.length) cmds.push({ type: "remove_notes", clip: clip.id, notes: edit.remove });
    if (op.startsWith("insert") && g.endOf(edit.update) > clipLength) cmds.push({ type: "resize_clip", clip: clip.id, length: Math.ceil(g.endOf(edit.update) / bar - 1e-9) * bar });
    if (cmds.length) await run(...cmds);
  };

  /** A music tool over the whole clip, in the highlighted key (one undo step in the studio). */
  const runTransform = async (t: Transform) => {
    try {
      await api.music(t.tool, transformArgs(t, clip.id, prefs.root, prefs.scale));
      useStudio.getState().setError(null);
    } catch (e) {
      useStudio.getState().setError(`${t.label}: ${e instanceof Error ? e.message : String(e)}`);
    }
  };

  // The note menu calls the latest actions, so they see the selection it made.
  const menuActions = useRef<NoteActions>(null!);
  menuActions.current = {
    remove: () => removeNotes([...selected]),
    duplicate,
    copy: () => void copy(),
    cut: () => copy() && removeNotes([...selected]),
    paste,
    selectAll: () => setSelected(new Set(notes.map((n) => n.id))),
    selectBy: (e) => {
      const selection = selectedNotes();
      const rule = e.rule({ grid, root: prefs.root, scale: prefs.scale, selection });
      // Within a selection of several notes; among all of them otherwise (and for same pitches).
      const pool = rule.kind !== "samePitch" && selection.length > 1 ? selection : notes;
      setSelected(selectBy(pool, rule));
    },
    transpose,
    quantise: doQuantise,
    dialog: openDialog,
    apply: runFunction,
    velocity: (v) => inspect("velocity", v),
    time: (op) => void runTime(op),
    loop: () => loopSelection(),
    transform: (t) => void runTransform(t),
    mute: toggleSelectionMuted,
    length: (op) => {
      const targets = selected.size ? selectedNotes() : shown;
      if (targets.length) updateNotes(targets, applyLength(op, targets, shown, bar));
    },
  };

  const zoomToFit = () => {
    const sel = selectedNotes();
    setView((v) => g.clampView(fitView(v, sel.length ? sel : shown, clipLength, grid || 0.25, strip)));
  };

  const setLanes = (p: Partial<LanePrefs>) => setPrefs({ lanes: { ...prefs.lanes, ...p } });

  const zoom = (f: number) =>
    setView((v) => {
      const half = (v.width - g.KEYS_W) / 2;
      const mid = v.scrollBeat + half / v.beatPx;
      const beatPx = clamp(v.beatPx * f, 6, 960);
      return g.clampView({ ...v, beatPx, scrollBeat: mid - half / beatPx });
    });

  /** The transport loops the selection's span (the clip without one); again turns it off. */
  const loopSelection = () => {
    const span = loopSpan(selectedNotes(), clip.start, clipLength, grid);
    const region = toggleLoop(project.loop_region, span);
    useStudio.getState().note("loop", { enabled: region !== null, region: region ?? span, from: "piano roll" });
    void run({ type: "set_loop_region", region });
  };

  /** Escape during a drag: drop its preview, so letting go commits nothing. */
  const cancelGesture = () => {
    drag.current = null;
    setOverlay(null);
    setMarquee(null);
    setRampLine(null);
    setLengthPreview(null);
    setPressedKey(null);
    keys.release();
  };

  /** An edit key with no note to act on: says so, and offers to select them all. */
  const noNote = (key: EditKey) =>
    nothingPicked(key, "note", key === "paste" || !notes.length ? undefined : { label: "Select all notes", run: () => setSelected(new Set(notes.map((n) => n.id))) });

  useShortcuts(
    "pianoroll",
    bindKeys(PIANOROLL_KEYS, {
      "Delete notes": () => (selected.size ? removeNotes([...selected]) : noNote("delete")),
      "Select all notes": () => setSelected(new Set(notes.map((n) => n.id))),
      "Invert note selection": () => setSelected(invertSelection(notes, selected)),
      "Copy notes": () => void (copy() || noNote("copy")),
      "Cut notes": () => (copy() ? removeNotes([...selected]) : noNote("cut")),
      "Paste at the cursor": () => (clipboard.length ? paste() : noNote("paste")),
      "Duplicate after the selection": () => (selected.size ? duplicate() : noNote("duplicate")),
      "Loop the selected notes (or the clip)": loopSelection,
      "Quantise starts": () => doQuantise(false),
      "Quantise starts and ends": () => doQuantise(true),
      "Quantise…": () => openDialog("quantize"),
      "Humanise…": () => openDialog("humanize"),
      "Glue touching notes of the same pitch": () => runFunction("Glue"),
      "Chop notes into grid-length pieces": () => runFunction("Chop"),
      "Transpose up (a scale step when locked)": () => step(1),
      "Transpose down (a scale step when locked)": () => step(-1),
      "Octave up": () => transpose(12),
      "Octave down": () => transpose(-12),
      "Nudge earlier": () => nudge(-1),
      "Nudge later": () => nudge(1),
      "Nudge earlier by a tick": () => nudge(-1, true),
      "Nudge later by a tick": () => nudge(1, true),
      "Shorten by a grid step": () => lengthen(-1),
      "Lengthen by a grid step": () => lengthen(1),
      "Velocity up 5%": () => louder(0.05),
      "Velocity down 5%": () => louder(-0.05),
      "Select the next note": () => walk(1),
      "Select the previous note": () => walk(-1),
      "Zoom to fit the selection (or the notes)": () => zoomToFit(),
      "Cancel the gesture in progress, else deselect notes": () => (drag.current ? cancelGesture() : setSelected(new Set())),
      "Mute / unmute notes": toggleSelectionMuted,
      "Draw tool": () => setPrefs({ tool: "draw" }),
      "Paint tool": () => setPrefs({ tool: "paint" }),
      "Select tool": () => setPrefs({ tool: "select" }),
      "Slice tool": () => setPrefs({ tool: "slice" }),
      "Glue tool": () => setPrefs({ tool: "glue" }),
      "Mute tool": () => setPrefs({ tool: "mute" }),
    }),
  );

  // ---- Pointer ----
  const at = (e: { clientX: number; clientY: number }): [number, number] => {
    const r = canvas.current!.getBoundingClientRect();
    return [e.clientX - r.left, e.clientY - r.top];
  };

  const begin = (e: React.PointerEvent, d: Partial<Drag> & { kind: DragKind }, x: number, y: number) => {
    drag.current = {
      x,
      y,
      moved: false,
      anchor: null,
      originals: [],
      preview: [],
      base: new Set(),
      scroll: { beat: view.scrollBeat, top: view.topPitch },
      lastPitch: d.anchor?.pitch ?? g.yToPitch(y, view),
      ...d,
    };
    canvas.current?.setPointerCapture(e.pointerId);
  };

  const onPointerDown = (e: React.PointerEvent) => {
    root.current?.focus({ preventScroll: true });
    const [x, y] = at(e);
    const region = g.regionAt(x, y, view);
    if (e.button === 1) {
      e.preventDefault();
      return begin(e, { kind: "pan" }, x, y);
    }
    if (region === "keys" && e.button === 0) {
      const p = g.clampPitch(g.yToPitch(y, view));
      setPressedKey(p);
      keys.press(p);
      return begin(e, { kind: "key" }, x, y);
    }
    if (region === "ruler" && e.button === 0) {
      if (Math.abs(x - g.beatToX(clipLength, view)) <= 7) return begin(e, { kind: "clipEnd" }, x, y);
      setCursor(Math.max(0, g.snapRound(g.xToBeat(x, view), e.altKey ? 0 : grid, bar)));
      return begin(e, { kind: "cursor" }, x, y);
    }
    // Alt- or right-drag in the velocity lane: a straight line ramps the crossed (selected) notes.
    if (region === "velocity" && (e.button === 2 || (e.button === 0 && e.altKey))) {
      setRampLine({ x0: x, y0: y, x1: x, y1: y });
      return begin(e, { kind: "ramp", base: new Set(selected) }, x, y);
    }
    if (region === "velocity" && e.button === 0) {
      const hit = g.hitVelocity(shown, x, view, selected);
      if (!hit) return;
      const targets = selected.has(hit.id) ? selectedNotes() : [hit];
      if (!selected.has(hit.id)) setSelected(new Set([hit.id]));
      return begin(e, { kind: "velocity", anchor: hit, originals: targets }, x, y);
    }
    if (region !== "grid") return;

    const hit = g.hitNote(shown, x, y, view);
    if (e.button === 2) {
      // Shift+right-click: the note menu (on the note's selection, or the empty grid's menu).
      if (e.shiftKey) {
        const inSel = !!hit && selected.has(hit.note.id);
        if (hit && !inSel) setSelected(new Set([hit.note.id]));
        const count = !hit ? 0 : inSel ? selected.size : 1;
        return openContextMenu(e.clientX, e.clientY, noteMenu(count, clipboard.length > 0, () => menuActions.current));
      }
      if (hit) removeNotes(selected.has(hit.note.id) ? [...selected] : [hit.note.id]);
      return;
    }
    if (e.button !== 0) return;
    // Scissors, glue and mute act on the notes they touch (Shift still selects).
    if (actsOnNotes(prefs.tool) && !e.shiftKey) {
      const kind = prefs.tool as "slice" | "glue" | "mute";
      const trail = hit ? [hit.note] : [];
      if (kind === "slice") setRampLine({ x0: x, y0: y, x1: x, y1: y });
      if (kind === "mute") previewMuted(trail);
      if (kind === "glue") setSelected(new Set(trail.map((n) => n.id)));
      return begin(e, { kind, anchor: hit?.note ?? null, trail, last: { x, y } }, x, y);
    }
    if (hit) {
      let sel = selected;
      if (e.shiftKey) {
        sel = new Set(selected);
        if (sel.has(hit.note.id)) sel.delete(hit.note.id);
        else sel.add(hit.note.id);
        setSelected(sel);
        if (!sel.has(hit.note.id)) return;
      } else if (!selected.has(hit.note.id)) {
        sel = new Set([hit.note.id]);
        setSelected(sel);
      }
      lastLength.current = hit.note.length;
      lastVelocity.current = hit.note.velocity;
      audition(hit.note.pitch, hit.note.velocity);
      const kind: DragKind = hit.zone === "end" ? "resize" : e.ctrlKey || e.metaKey ? "copy" : "move";
      return begin(e, { kind, anchor: hit.note, originals: shown.filter((n) => sel.has(n.id)) }, x, y);
    }
    if (prefs.tool === "paint" && !e.shiftKey) {
      const gr = e.altKey ? 0 : grid;
      const pitch = view.rows ? g.yToPitch(y, view) : onScale(g.clampPitch(g.yToPitch(y, view)));
      const pitches = drums ? [pitch] : chordPitches(pitch, prefs.chord, { root: prefs.root, scale: prefs.scale });
      const origin = Math.max(0, g.snapFloor(g.xToBeat(x, view), gr, bar));
      const stroke = startStroke(origin, paintSpacing(gr, lastLength.current), pitches, lastLength.current, lastVelocity.current, DRAFT);
      setOverlay(new Map(stroke.notes.map((n) => [n.id, n])));
      setSelected(new Set());
      pitches.forEach((p) => audition(p, lastVelocity.current));
      return begin(e, { kind: "paint", stroke }, x, y);
    }
    if (prefs.tool === "draw" && !e.shiftKey) {
      const pitch = view.rows ? g.yToPitch(y, view) : onScale(g.clampPitch(g.yToPitch(y, view)));
      const start = Math.max(0, g.snapFloor(g.xToBeat(x, view), e.altKey ? 0 : grid, bar));
      // Drum hits are single notes; fold keeps chords (their pitches get rows).
      const pitches = drums ? [pitch] : chordPitches(pitch, prefs.chord, { root: prefs.root, scale: prefs.scale });
      const drafts: Note[] = pitches.map((p, i) => ({
        id: DRAFT - i,
        pitch: p,
        start,
        length: lastLength.current,
        velocity: lastVelocity.current,
      }));
      setOverlay(new Map(drafts.map((n) => [n.id, n])));
      setSelected(new Set());
      drafts.forEach((n) => audition(n.pitch, n.velocity));
      return begin(e, { kind: "draw", anchor: drafts[0], originals: drafts, preview: drafts }, x, y);
    }
    if (!e.shiftKey) setSelected(new Set());
    setCursor(Math.max(0, g.snapRound(g.xToBeat(x, view), e.altKey ? 0 : grid, bar)));
    begin(e, { kind: "marquee", base: e.shiftKey ? new Set(selected) : new Set() }, x, y);
  };

  /** The mute tool's preview: the notes passed over, each toggled. */
  const previewMuted = (trail: Note[]) => setOverlay(trail.length ? new Map(trail.map((n) => [n.id, { ...n, muted: !n.muted }])) : null);

  const hover = (x: number, y: number) => {
    const cv = canvas.current!;
    const region = g.regionAt(x, y, view);
    let cur = "default";
    if (region === "grid") {
      const hit = g.hitNote(shown, x, y, view);
      if (actsOnNotes(prefs.tool)) cur = cursorOf(prefs.tool);
      else cur = hit ? (hit.zone === "end" ? "ew-resize" : "move") : cursorOf(prefs.tool);
    } else if (region === "ruler") cur = Math.abs(x - g.beatToX(clipLength, view)) <= 7 ? "ew-resize" : "text";
    else if (region === "velocity") cur = g.hitVelocity(shown, x, view, selected) ? "ns-resize" : "crosshair";
    else if (region === "keys") cur = "pointer";
    cv.style.cursor = cur;
    const p = region === "grid" || region === "keys" ? g.yToPitch(y, view) : null;
    if (p !== hoverPitch) setHoverPitch(p);
    // A drum row's key has room for a short name only.
    const row = drums && p !== null ? `${drumName(p) ?? g.pitchName(p)}: ` : "";
    cv.dataset.hint = row + rollHint(region, prefs.tool, region === "grid" && !!g.hitNote(shown, x, y, view));
  };

  // A drag held at the edge scrolls the notes on under it, up to a bar past the clip's end.
  const trackDrag = useEdgeScroll({
    drag: () => {
      const d = drag.current;
      if (!d || d.kind === "pan" || d.kind === "key") return null;
      const free = d.kind === "move" || d.kind === "copy" || d.kind === "marquee" || d.kind === "paint";
      return { key: d, x: free || ["resize", "draw", "ramp", "clipEnd", "cursor"].includes(d.kind), y: free };
    },
    box: () => {
      const r = canvas.current?.getBoundingClientRect();
      return r ? { left: r.left + g.KEYS_W, top: r.top + g.RULER_H, right: r.right, bottom: r.top + g.gridBottom(view) } : null;
    },
    at: { x: view.scrollBeat * view.beatPx, y: -view.topPitch * view.keyH, zoom: view.beatPx * view.keyH },
    scroll: (dx, dy) =>
      setView((v) => {
        const past = g.xToBeat(v.width, v) >= clipLength + bar && drag.current?.kind !== "clipEnd";
        return g.clampView({ ...v, scrollBeat: v.scrollBeat + (past ? Math.min(0, dx) : dx) / v.beatPx, topPitch: v.topPitch - dy / v.keyH });
      }),
    shift: (dx, dy) => {
      const d = drag.current;
      if (!d) return;
      d.x -= dx;
      d.y -= dy;
      if (d.last) d.last = { x: d.last.x - dx, y: d.last.y - dy };
    },
    again: (e) => onPointerMove(e as React.PointerEvent<HTMLCanvasElement>),
  });

  const onPointerMove = (e: React.PointerEvent) => {
    const [x, y] = at(e);
    const d = drag.current;
    if (!d) return hover(x, y);
    if (!d.moved && Math.abs(x - d.x) + Math.abs(y - d.y) < 3) return;
    d.moved = true;
    const gr = e.altKey ? 0 : grid;
    const show = (ns: Note[]) => {
      d.preview = ns;
      setOverlay(new Map(ns.map((n) => [n.id, n])));
    };
    switch (d.kind) {
      case "paint": {
        const pitch = view.rows ? g.yToPitch(y, view) : onScale(g.clampPitch(g.yToPitch(y, view)));
        const pitches = drums ? [pitch] : chordPitches(pitch, prefs.chord, { root: prefs.root, scale: prefs.scale });
        if (extendStroke(d.stroke!, g.xToBeat(x, view), pitches)) {
          setOverlay(new Map(d.stroke!.notes.map((n) => [n.id, n])));
          if (pitch !== d.lastPitch) {
            d.lastPitch = pitch;
            audition(pitch, lastVelocity.current);
          }
        }
        return;
      }
      case "slice":
        setRampLine({ x0: d.x, y0: d.y, x1: x, y1: y });
        return;
      case "glue":
      case "mute": {
        const trail = d.trail!;
        const more = notesAlong(notes, d.last!.x, d.last!.y, x, y, view).filter((n) => !trail.some((m) => m.id === n.id));
        d.last = { x, y };
        if (!more.length) return;
        trail.push(...more);
        if (d.kind === "mute") previewMuted(trail);
        else setSelected(new Set(trail.map((n) => n.id)));
        return;
      }
      case "pan":
        setView((v) => g.clampView({ ...v, scrollBeat: d.scroll.beat - (x - d.x) / v.beatPx, topPitch: d.scroll.top + (y - d.y) / v.keyH }));
        return;
      case "key": {
        const p = g.clampPitch(g.yToPitch(y, view));
        if (p !== pressedKey) {
          setPressedKey(p);
          keys.press(p);
        }
        return;
      }
      case "cursor":
        setCursor(Math.max(0, g.snapRound(g.xToBeat(x, view), gr, bar)));
        return;
      case "clipEnd":
        setLengthPreview(Math.max(gr || 0.25, g.snapRound(g.xToBeat(x, view), gr, bar)));
        return;
      case "marquee": {
        const r = { x0: d.x, y0: d.y, x1: x, y1: y };
        setMarquee(r);
        setSelected(new Set([...d.base, ...g.notesInRect(shown, r, view)]));
        return;
      }
      case "move":
      case "copy": {
        const a = d.anchor!;
        const raw = a.start + (x - d.x) / view.beatPx;
        const dt = g.clampShift(d.originals, (gr > 0 ? g.snapRound(raw, gr, bar) : raw) - a.start);
        const copying = d.kind === "copy";
        const ai = d.originals.indexOf(a);
        // Folded: the notes step between the shown rows.
        const moved = view.rows
          ? shiftRows(d.originals, g.yToRow(y, view) - g.yToRow(d.y, view), view.rows)
          : (() => {
              const rawDp = g.yToPitch(y, view) - g.yToPitch(d.y, view);
              // Locked: the dragged note lands on the scale, the others move with it.
              const dp = g.clampTranspose(d.originals, locked ? onScale(a.pitch + rawDp) - a.pitch : rawDp);
              return d.originals.map((n) => ({ ...n, pitch: n.pitch + dp }));
            })();
        const landed = moved[ai]?.pitch ?? a.pitch;
        if (landed !== d.lastPitch) {
          d.lastPitch = landed;
          audition(d.lastPitch, a.velocity);
        }
        show(moved.map((n, i) => ({ ...n, id: copying ? DRAFT - i : n.id, start: tidy(n.start + dt) })));
        return;
      }
      case "resize": {
        const a = d.anchor!;
        const end = a.start + a.length + (x - d.x) / view.beatPx;
        const delta = (gr > 0 ? g.snapRound(end, gr, bar) : end) - (a.start + a.length);
        show(d.originals.map((n) => ({ ...n, length: tidy(Math.max(gr > 0 ? Math.min(gr, n.length) : g.MIN_LENGTH, n.length + delta)) })));
        return;
      }
      case "draw": {
        const a = d.anchor!;
        const end = g.xToBeat(x, view);
        const length = Math.max(gr > 0 ? gr : g.MIN_LENGTH, (gr > 0 ? g.snapRound(end, gr, bar) : end) - a.start);
        show(d.originals.map((n) => ({ ...n, length: tidy(length) })));
        return;
      }
      case "ramp": {
        setRampLine({ x0: d.x, y0: d.y, x1: x, y1: clamp(y, g.gridBottom(view), view.height) });
        const b = (px: number) => g.xToBeat(px, view) - 2 / view.beatPx;
        const ramped = velocityRamp(notes, b(d.x), g.yToVelocity(d.y, view), b(x), g.yToVelocity(y, view), d.base);
        d.preview = ramped;
        setOverlay(ramped.length ? new Map(ramped.map((n) => [n.id, n])) : null);
        return;
      }
      case "velocity": {
        const a = d.anchor!;
        const delta = g.yToVelocity(y, view) - a.velocity;
        show(d.originals.map((n) => ({ ...n, velocity: Math.round(clamp(n.velocity + delta, 0.01, 1) * 100) / 100 })));
        return;
      }
    }
  };

  const onPointerUp = (e: React.PointerEvent) => {
    const d = drag.current;
    drag.current = null;
    if (canvas.current?.hasPointerCapture(e.pointerId)) canvas.current.releasePointerCapture(e.pointerId);
    if (!d) return;
    switch (d.kind) {
      case "key":
        setPressedKey(null);
        keys.release();
        return;
      case "paint": {
        const painted = paintedNotes(d.stroke!, notes);
        if (!painted.length) return setOverlay(null);
        hold();
        void addNotes(painted.map(spec));
        return;
      }
      case "slice": {
        setRampLine(null);
        const gr = e.altKey ? 0 : grid;
        const [x, y] = at(e);
        // A click cuts the note under it at the snapped beat; a drag cuts every note it crosses.
        const cuts = !d.moved
          ? d.anchor
            ? [sliceNote(d.anchor, g.xToBeat(d.x, view), gr, bar)].filter((c): c is Cut => !!c)
            : []
          : sliceAlong(notes, { b0: g.xToBeat(d.x, view), q0: yToQ(d.y, view), b1: g.xToBeat(x, view), q1: yToQ(y, view) }, gr, (p) => g.rowOfPitch(p, view), bar);
        void runCuts(cuts);
        return;
      }
      case "glue": {
        // A click joins the note with the next one it touches; a drag glues what it passed over.
        const next = !d.moved && d.anchor ? nextTouching(notes, d.anchor) : null;
        const targets = next ? [d.anchor!, next] : d.moved ? d.trail! : [];
        const edit = glue(targets);
        if (edit.update.length || edit.remove.length) void runEdit(targets, edit);
        return;
      }
      case "mute": {
        const cmds = muteCommands(clip.id, toggleMuted(d.trail!));
        if (!cmds.length) return setOverlay(null);
        hold();
        void run(...cmds);
        return;
      }
      case "clipEnd":
        if (lengthPreview !== null && Math.abs(lengthPreview - clip.length) > 1e-9) {
          void run({ type: "resize_clip", clip: clip.id, length: lengthPreview });
          setTimeout(() => setLengthPreview(null), 1500);
        } else setLengthPreview(null);
        return;
      case "marquee":
        setMarquee(null);
        return;
      case "ramp":
        setRampLine(null);
        // All the ramped notes in one run call: one undo step.
        if (d.moved && d.preview.length) updateNotes(notes, d.preview);
        else setOverlay(null);
        return;
      case "draw": {
        const drawn = d.preview.length ? d.preview : d.originals;
        if (drawn[0]) lastLength.current = drawn[0].length;
        hold();
        void addNotes(drawn.map(spec));
        return;
      }
      case "copy":
        if (d.moved && d.preview.length) {
          hold();
          void addNotes(d.preview.map(spec));
        } else setOverlay(null);
        return;
      case "move":
      case "resize":
      case "velocity":
        if (!d.moved) {
          // A click (no drag) on a note of a bigger selection selects just it.
          if (d.kind === "move" && !e.shiftKey && d.anchor) setSelected(new Set([d.anchor.id]));
          setOverlay(null);
          return;
        }
        if (d.kind === "resize" && d.preview.length === 1) lastLength.current = d.preview[0].length;
        if (d.kind === "velocity" && d.preview.length) lastVelocity.current = d.preview[0].velocity;
        updateNotes(d.originals, d.preview);
        return;
      default:
        return;
    }
  };

  const onDoubleClick = (e: React.MouseEvent) => {
    const [x, y] = at(e);
    // Double-click a key: select every note of that pitch (Shift adds to the selection).
    if (g.regionAt(x, y, view) === "keys") {
      const p = g.clampPitch(g.yToPitch(y, view));
      setSelected(selectPitch(notes, p, e.shiftKey ? selected : new Set()));
      return;
    }
    if (prefs.tool !== "select") return;
    if (g.regionAt(x, y, view) !== "grid") return;
    const hit = g.hitNote(notes, x, y, view);
    if (hit) removeNotes([hit.note.id]);
    else {
      const start = Math.max(0, g.snapFloor(g.xToBeat(x, view), grid, bar));
      void addNotes([{ pitch: g.clampPitch(g.yToPitch(y, view)), start, length: lastLength.current, velocity: lastVelocity.current }]);
    }
  };

  return (
    <div className="panel pianoroll" ref={root} tabIndex={0}>
      <Toolbar
        clipName={clip.name}
        trackName={track?.name ?? ""}
        color={color}
        tool={prefs.tool}
        setTool={(tool) => setPrefs({ tool })}
        snap={prefs.snap}
        setSnap={(snap) => setPrefs({ snap })}
        root={prefs.root}
        setRoot={(r) => setPrefs({ root: r })}
        scale={prefs.scale}
        setScale={(scale) => setPrefs({ scale })}
        onDetectKey={() => {
          const k = detectKey(notes);
          if (k) setPrefs({ root: k.root, scale: k.scale });
          useStudio.getState().setError(k ? null : "Too few different notes to tell the key");
        }}
        clipLength={clipLength}
        bar={bar}
        onLength={(length) => void run({ type: "resize_clip", clip: clip.id, length })}
        onQuantise={() => doQuantise(false)}
        onQuantiseDialog={() => openDialog("quantize")}
        qStrength={prefs.qStrength}
        setQStrength={(qStrength) => setPrefs({ qStrength })}
        qSwing={prefs.qSwing}
        setQSwing={(qSwing) => setPrefs({ qSwing })}
        selectedCount={selected.size}
        noteCount={notes.length}
        onZoom={zoom}
        onFit={zoomToFit}
        chord={prefs.chord}
        setChord={(chord) => setPrefs({ chord })}
        ghosts={prefs.ghosts}
        setGhosts={(ghosts) => setPrefs({ ghosts })}
        fold={prefs.fold}
        setFold={(fold) => setPrefs({ fold })}
        drums={drums}
        // Back to following the instrument when the choice matches it.
        setDrums={(on) => setPrefs({ drums: on === drumsAuto ? null : on })}
        ghostSource={String(parseGhostSource(prefs.ghostSource, project))}
        ghostSources={ghostSources(project, clip)}
        setGhostSource={(ghostSource) => setPrefs({ ghostSource, ghosts: true })}
        chords={prefs.chords}
        setChords={(chords) => setPrefs({ chords })}
        arp={
          <ArpButton
            clip={clip.id}
            notes={selected.size ? notes.filter((n) => selected.has(n.id)) : notes}
            run={run}
            onDone={(ids) => setSelected(new Set(ids))}
          />
        }
        strum={<StrumButton notes={selected.size ? notes.filter((n) => selected.has(n.id)) : notes} apply={updateNotes} />}
        follow={prefs.follow}
        setFollow={(follow) => setPrefs({ follow })}
        lock={prefs.lock}
        setLock={(lock) => setPrefs({ lock })}
        chordName={chordName}
        onFunction={runFunction}
        inspected={inspected ?? null}
        onInspect={inspect}
        extra={
          <StepInput
            clip={clip}
            bar={bar}
            grid={grid}
            cursor={cursor}
            setCursor={setCursor}
            run={run}
            onAdded={(ids) => {
              stepped.current = ids;
              setSelected(new Set(ids));
            }}
          />
        }
      />
      <div className="pr-canvas-wrap" ref={wrap}>
        <canvas
          ref={canvas}
          style={{ width: view.width, height: view.height }}
          // The view, for tests that click at beat / pitch coordinates (see geometry.ts).
          data-testid="pianoroll-grid"
          data-beat-px={view.beatPx}
          data-key-h={view.keyH}
          data-scroll-beat={view.scrollBeat}
          data-top-pitch={view.topPitch}
          // Folded: the shown pitches from the top row down (data-top-pitch is then a row number).
          data-rows={view.rows ? [...view.rows.pitches].reverse().join(",") : undefined}
          data-drums={view.drums ? "true" : undefined}
          data-note-count={notes.length}
          data-loop={project.loop_region ? project.loop_region.join(",") : ""}
          data-ghost-count={ghosts.length}
          data-chords={chordSpans ? chordTrackText(chordSpans) : ""}
          data-selected-count={selected.size}
          onPointerDown={onPointerDown}
          onPointerMove={(e) => {
            trackDrag(e);
            onPointerMove(e);
          }}
          onPointerUp={onPointerUp}
          onPointerCancel={() => drag.current && cancelGesture()}
          onPointerLeave={() => !drag.current && hoverPitch !== null && setHoverPitch(null)}
          onDoubleClick={onDoubleClick}
          onContextMenu={(e) => e.preventDefault()}
        />
        {playing && (
          <div
            className="pr-playhead-box"
            style={{ left: g.KEYS_W, top: g.RULER_H, width: Math.max(0, view.width - g.KEYS_W), height: Math.max(0, g.gridBottom(view) - g.RULER_H) }}
          >
            <div className="pr-playhead" ref={head} data-testid="pianoroll-playhead" />
          </div>
        )}
        {prefs.lanes.lane === "velocity" && room.velocity && <LaneSelect clip={clip} lane="velocity" onPick={(lane) => setLanes({ lane })} />}
      </div>
      <ControllerStrip clip={clip} view={view} setView={setView} grid={grid} bar={bar} color={color} clipLength={clipLength} prefs={prefs.lanes} setPrefs={setLanes} max={room.max} />
      <AutomationLane clip={clip} track={track} view={view} grid={grid} bar={bar} />
      {dialogProps && dialog.kind === "quantize" && (
        <QuantizeDialog
          {...dialogProps}
          snap={prefs.snap}
          strength={prefs.qStrength}
          swing={prefs.qSwing}
          timeSignature={ts}
          onSettings={(qStrength, qSwing) => setPrefs({ qStrength, qSwing })}
        />
      )}
      {dialogProps && dialog.kind === "humanize" && <HumanizeDialog {...dialogProps} bpm={project.tempo_bpm} />}
    </div>
  );
}
