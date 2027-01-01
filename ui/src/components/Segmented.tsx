import "./widgets.css";

export interface SegmentedProps {
  value: number;
  /** Labels of indices 0, 1, ... */
  options: readonly string[];
  onChange: (index: number) => void;
  label?: string;
  /** What each choice does, as its tooltip. */
  hints?: readonly string[];
  /** Draw the label under the buttons, like a knob's (default). Off in toolbars, where the label
   * only names the group for screen readers. */
  showLabel?: boolean;
  disabled?: boolean;
  /** Driven by an automation lane: marked, with `title` saying so. */
  automated?: boolean;
  title?: string;
}

/** A row of latching buttons for a short choice (range 16'/8'/4', chorus I/II): one is on. */
export function Segmented({ value, options, onChange, label, hints, showLabel = true, disabled, automated, title }: SegmentedProps) {
  const at = Math.round(value);
  return (
    <div className={`w-seg-wrap${automated ? " is-automated" : ""}`} title={title}>
      <div className="w-seg" role="radiogroup" aria-label={label}>
        {options.map((o, i) => (
          <button
            key={i}
            type="button"
            role="radio"
            aria-checked={i === at}
            title={hints?.[i]}
            className={`w-seg-btn${i === at ? " is-on" : ""}`}
            disabled={disabled}
            onClick={(e) => {
              e.stopPropagation();
              if (i !== at) onChange(i);
            }}
            onKeyDown={(e) => {
              const dir = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
              if (!dir) return;
              e.preventDefault();
              e.stopPropagation();
              const next = Math.max(0, Math.min(options.length - 1, at + dir));
              if (next !== at) onChange(next);
              const sib = (e.currentTarget.parentElement?.children[next] as HTMLElement | undefined);
              sib?.focus();
            }}
            tabIndex={i === at ? 0 : -1}
          >
            {o}
          </button>
        ))}
      </div>
      {label && showLabel && <div className="w-param-label">{label}</div>}
    </div>
  );
}
