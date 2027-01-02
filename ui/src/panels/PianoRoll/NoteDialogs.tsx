// The piano roll's Quantise (Alt+Q) and Humanise (Alt+H) dialogs. They work on the notes the
// editor hands them (the selection, or every note), show the result live on the grid through
// the editor's preview overlay, and hand the edited notes back on Apply: the editor commits
// them as one run call, so one undo step. The settings outlive the dialog.

import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import type { Note } from "../../api/types";
import { NumberDrag, Segmented, Select, Toggle } from "../../components";
import { DialogClose } from "../../components/DialogClose";
import { barBeats, gridOf, SNAPS } from "./geometry";
import { DEFAULT_HUMANIZE, humanizeNotes, newSeed, type HumanizeSettings } from "./humanize";
import { DEFAULT_QUANTIZE, QUANTIZE_MOVES, quantizeNotes, type QuantizeMove } from "./quantize";
import { holdKeys } from "../../shortcuts";

export type NoteDialogKind = "quantize" | "humanize";

interface DialogProps {
  /** The notes the dialog edits. */
  targets: readonly Note[];
  /** The edited notes while previewing (null: no preview). */
  onPreview: (after: Note[] | null) => void;
  onApply: (after: Note[]) => void;
  onClose: () => void;
}

const pct = (v: number) => `${v}%`;
const pm = (unit: string) => (v: number) => `±${v}${unit}`;
const num = (t: string) => parseFloat(t.replace(/[^\d.-]/g, ""));
const GRIDS = SNAPS.filter((s) => s.beats !== 0);

// ---- Quantise -------------------------------------------------------------------------------

interface QuantizeState {
  /** A SNAPS value (-1 = a bar). */
  snap: number;
  /** Percent. */
  strength: number;
  swing: number;
  window: number;
  move: QuantizeMove;
  /** A SNAPS value. */
  fixed: number;
  preview: boolean;
}

let lastQuantize: Omit<QuantizeState, "snap" | "strength" | "swing"> = {
  window: DEFAULT_QUANTIZE.window * 100,
  move: DEFAULT_QUANTIZE.move,
  fixed: DEFAULT_QUANTIZE.fixedLength,
  preview: true,
};

export interface QuantizeDialogProps extends DialogProps {
  /** The editor's snap (its grid is the default) and quantise strength / swing (0..1). */
  snap: number;
  strength: number;
  swing: number;
  timeSignature: readonly [number, number];
  /** Strength and swing (0..1) on Apply, for the toolbar's quick quantise. */
  onSettings: (strength: number, swing: number) => void;
}

export function QuantizeDialog(p: QuantizeDialogProps) {
  const [s, setS] = useState<QuantizeState>(() => ({
    ...lastQuantize,
    snap: p.snap === 0 ? 0.25 : p.snap,
    strength: Math.round(p.strength * 100),
    swing: Math.round(p.swing * 100),
  }));
  const set = (x: Partial<QuantizeState>) => setS((o) => ({ ...o, ...x }));
  const after = useMemo(
    () =>
      quantizeNotes(p.targets, {
        grid: gridOf(s.snap, p.timeSignature),
        bar: barBeats(p.timeSignature),
        strength: s.strength / 100,
        swing: s.swing / 100,
        window: s.window / 100,
        move: s.move,
        fixedLength: gridOf(s.fixed, p.timeSignature),
      }),
    [p.targets, p.timeSignature, s],
  );
  const applied = usePreview(s.preview ? after : null, p.onPreview);
  const apply = () => {
    applied.current = true;
    lastQuantize = { window: s.window, move: s.move, fixed: s.fixed, preview: s.preview };
    p.onSettings(s.strength / 100, s.swing / 100);
    p.onApply(after);
  };
  const grids = GRIDS.map((g) => ({ value: g.beats, label: g.label }));

  return (
    <Dialog title="Quantise" count={p.targets.length} moved={after.length} onApply={apply} onClose={p.onClose} preview={s.preview} setPreview={(preview) => set({ preview })}>
      <Field label="Grid" hint="Triplet and dotted grids too">
        <Select label="Quantise grid" value={s.snap} options={grids} onChange={(snap) => set({ snap })} />
      </Field>
      <Field label="Move">
        <Select label="What moves" value={s.move} options={QUANTIZE_MOVES} onChange={(move) => set({ move })} />
      </Field>
      {s.move === "fixed" && (
        <Field label="Length" hint="Every note's new length">
          <Select label="Fixed length" value={s.fixed} options={grids} onChange={(fixed) => set({ fixed })} />
        </Field>
      )}
      <Field label="Strength" hint="How far notes move toward the grid; apply again to pull them closer">
        <NumberDrag title="Strength" value={s.strength} min={0} max={100} step={1} pixelsPerStep={2} format={pct} parse={num} width={56} onCommit={(strength) => set({ strength })} />
      </Field>
      <Field label="Swing" hint="Off-beat grid lines land this much of a step late">
        <NumberDrag title="Swing" value={s.swing} min={0} max={75} step={1} pixelsPerStep={2} format={pct} parse={num} width={56} onCommit={(swing) => set({ swing })} />
      </Field>
      <Field label="Window" hint="Only notes within this much of a grid step of a line move (100% = all)">
        <NumberDrag title="Capture window" value={s.window} min={0} max={100} step={1} pixelsPerStep={2} format={pct} parse={num} width={56} onCommit={(window) => set({ window })} />
      </Field>
    </Dialog>
  );
}

// ---- Humanise -------------------------------------------------------------------------------

let lastHumanize: HumanizeSettings & { preview: boolean } = { ...DEFAULT_HUMANIZE, preview: true };

export interface HumanizeDialogProps extends DialogProps {
  bpm: number;
}

export function HumanizeDialog(p: HumanizeDialogProps) {
  const [s, setS] = useState(lastHumanize);
  const set = (x: Partial<typeof s>) => setS((o) => ({ ...o, ...x }));
  const after = useMemo(() => {
    const out = humanizeNotes(p.targets, s, p.bpm);
    const near = (a: number, b: number) => Math.abs(a - b) < 1e-9;
    return out.filter((n, i) => {
      const o = p.targets[i];
      return !(near(n.start, o.start) && near(n.length, o.length) && near(n.velocity, o.velocity));
    });
  }, [p.targets, p.bpm, s]);
  const applied = usePreview(s.preview ? after : null, p.onPreview);
  const apply = () => {
    applied.current = true;
    lastHumanize = s;
    p.onApply(after);
  };
  const ms = s.unit === "ms";

  return (
    <Dialog title="Humanise" count={p.targets.length} moved={after.length} onApply={apply} onClose={p.onClose} preview={s.preview} setPreview={(preview) => set({ preview })}>
      <Field label="Timing" hint={ms ? "Starts move up to this many milliseconds either way" : "Starts move up to this many ticks (960 a beat) either way"}>
        <NumberDrag title="Timing" value={s.timing} min={0} max={ms ? 250 : 480} step={1} pixelsPerStep={2} format={pm(ms ? " ms" : "")} parse={num} width={64} onCommit={(timing) => set({ timing })} />
        <Segmented label="Timing unit" showLabel={false} value={ms ? 1 : 0} options={["Ticks", "ms"]} onChange={(i) => set({ unit: i ? "ms" : "ticks" })} />
      </Field>
      <Field label="Velocity" hint="Up to this many points of velocity either way">
        <NumberDrag title="Velocity" value={s.velocity} min={0} max={50} step={1} pixelsPerStep={2} format={pm("%")} parse={num} width={64} onCommit={(velocity) => set({ velocity })} />
      </Field>
      <Field label="Length" hint="Lengths change by up to this percent either way">
        <NumberDrag title="Length" value={s.length} min={0} max={50} step={1} pixelsPerStep={2} format={pm("%")} parse={num} width={64} onCommit={(length) => set({ length })} />
      </Field>
      <Field label="Seed" hint="The same seed and settings always give the same result">
        <NumberDrag title="Seed" value={s.seed} min={1} max={99999} step={1} pixelsPerStep={2} width={64} onCommit={(seed) => set({ seed })} />
        <button type="button" className="pr-btn" title="Another random seed" onClick={() => set({ seed: newSeed() })}>
          New seed
        </button>
      </Field>
    </Dialog>
  );
}

// ---- Shared ---------------------------------------------------------------------------------

/** Shows `after` on the grid while it changes; clears the preview when the dialog goes. */
function usePreview(after: Note[] | null, onPreview: (after: Note[] | null) => void) {
  const cb = useRef(onPreview);
  cb.current = onPreview;
  const applied = useRef(false);
  useEffect(() => cb.current(after), [after]);
  // Unmount: a cancel clears the preview (Apply has already replaced it with the edit).
  useEffect(() => () => void (applied.current || cb.current(null)), []);
  return applied;
}

function Field({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <div className="pr-dlg-field" title={hint}>
      <span className="pr-dlg-label">{label}</span>
      <span className="pr-dlg-ctl">{children}</span>
    </div>
  );
}

interface ShellProps {
  title: string;
  count: number;
  moved: number;
  preview: boolean;
  setPreview: (on: boolean) => void;
  onApply: () => void;
  onClose: () => void;
  children: ReactNode;
}

/** A small modal sheet over a light backdrop (the preview shows through): Enter applies, Esc closes. */
function Dialog({ title, count, moved, preview, setPreview, onApply, onClose, children }: ShellProps) {
  const applyBtn = useRef<HTMLButtonElement>(null);
  useEffect(() => applyBtn.current?.focus(), []);
  return createPortal(
    <div className="overlay pr-dlg-overlay" onPointerDown={onClose}>
      <div
        className="pr-dlg"
        role="dialog"
        aria-label={title}
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          // A modal: the editor's and the app's keys wait until it closes.
          holdKeys(e);
          const field = (e.target as HTMLElement).closest("input, select, textarea, .w-number");
          if (e.key === "Escape") onClose();
          else if (e.key === "Enter" && !field) onApply();
          else return;
          e.preventDefault();
        }}
      >
        <div className="pr-dlg-head">
          <span className="pr-dlg-title">{title}</span>
          <span className="muted">
            {count} note{count === 1 ? "" : "s"}
          </span>
          <DialogClose onClose={onClose} />
        </div>
        <div className="pr-dlg-body">{children}</div>
        <div className="pr-dlg-foot">
          <Toggle on={preview} onChange={setPreview} label="Preview" wide title="Show the result on the grid while the dialog is open" />
          <span className="muted pr-dlg-moved" aria-live="polite">
            {moved} note{moved === 1 ? "" : "s"} change{moved === 1 ? "s" : ""}
          </span>
          <button type="button" onClick={onClose}>
            Cancel
          </button>
          <button type="button" className="on" ref={applyBtn} onClick={onApply}>
            Apply
          </button>
        </div>
      </div>
    </div>,
    document.body,
  );
}
