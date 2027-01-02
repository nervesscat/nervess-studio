import { useState } from "react";
import { FormOverlay } from "../../components";

export interface Field {
  id: string;
  label: string;
  type?: "text" | "textarea" | "checkbox";
  initial?: string | boolean;
  placeholder?: string;
}

export interface FormDialogProps {
  title: string;
  fields: readonly Field[];
  submit: string;
  /** Throws to show the error and keep the dialog open. */
  onSubmit: (values: Record<string, string | boolean>) => Promise<void>;
  onClose: () => void;
}

/** A small modal form (save as preset, rename, save as template). The first field is required. */
export function FormDialog({ title, fields, submit, onSubmit, onClose }: FormDialogProps) {
  const [values, setValues] = useState<Record<string, string | boolean>>(() =>
    Object.fromEntries(fields.map((f) => [f.id, f.initial ?? (f.type === "checkbox" ? false : "")])),
  );
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const first = fields[0];
  const ready = !first || first.type === "checkbox" || String(values[first.id] ?? "").trim() !== "";

  const go = async () => {
    if (!ready || busy) return;
    setBusy(true);
    setError(null);
    try {
      await onSubmit(values);
      onClose();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const set = (id: string, v: string | boolean) => setValues((s) => ({ ...s, [id]: v }));

  return (
    <FormOverlay onClose={onClose}>
      <form
        className="ps-dialog"
        role="dialog"
        aria-label={title}
        onSubmit={(e) => {
          e.preventDefault();
          void go();
        }}
        onKeyDown={(e) => e.key === "Escape" && onClose()}
      >
        <div className="ps-dialog-head">{title}</div>
        <div className="ps-dialog-body">
          {fields.map((f, i) =>
            f.type === "checkbox" ? (
              <label key={f.id} className="ps-check">
                <input type="checkbox" checked={!!values[f.id]} onChange={(e) => set(f.id, e.target.checked)} />
                {f.label}
              </label>
            ) : (
              <label key={f.id} className="ps-field">
                <span>{f.label}</span>
                {f.type === "textarea" ? (
                  <textarea value={String(values[f.id])} placeholder={f.placeholder} onChange={(e) => set(f.id, e.target.value)} rows={3} />
                ) : (
                  <input value={String(values[f.id])} placeholder={f.placeholder} autoFocus={i === 0} onFocus={(e) => i === 0 && e.target.select()} onChange={(e) => set(f.id, e.target.value)} />
                )}
              </label>
            ),
          )}
          {error && <div className="ps-error">{error}</div>}
        </div>
        <div className="ps-dialog-foot">
          <button type="button" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="on" disabled={!ready || busy}>
            {submit}
          </button>
        </div>
      </form>
    </FormOverlay>
  );
}
