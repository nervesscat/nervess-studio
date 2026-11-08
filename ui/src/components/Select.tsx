import "./widgets.css";

export interface SelectOption<T extends string | number> {
  value: T;
  label: string;
}

export interface SelectProps<T extends string | number> {
  value: T;
  options: readonly SelectOption<T>[];
  onChange: (value: T) => void;
  title?: string;
  /** Its accessible name; the title when not given. */
  label?: string;
  disabled?: boolean;
  /** Fixed width in px. */
  width?: number;
}

/** A compact themed dropdown. */
export function Select<T extends string | number>({ value, options, onChange, title, label, disabled, width }: SelectProps<T>) {
  const index = options.findIndex((o) => o.value === value);
  return (
    <select
      className="w-select"
      value={index}
      title={title}
      aria-label={label ?? title}
      disabled={disabled}
      style={width ? { width } : undefined}
      onChange={(e) => {
        const o = options[Number(e.target.value)];
        if (o) onChange(o.value);
      }}
      onKeyDown={(e) => e.stopPropagation()}
    >
      {index < 0 && <option value={-1}>{String(value)}</option>}
      {options.map((o, i) => (
        <option key={i} value={i}>
          {o.label}
        </option>
      ))}
    </select>
  );
}
