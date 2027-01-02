import "./widgets.css";

export interface SelectOption<T extends string | number> {
  value: T;
  label: string;
  /** Options in a row with the same group stand under it as a heading. */
  group?: string;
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

type Indexed<T extends string | number> = { o: SelectOption<T>; i: number };

/** The options split where their group changes, each with its place in the list. */
export function grouped<T extends string | number>(options: readonly SelectOption<T>[]): { group?: string; items: Indexed<T>[] }[] {
  const out: { group?: string; items: Indexed<T>[] }[] = [];
  options.forEach((o, i) => {
    const last = out.at(-1);
    if (last && last.group === o.group) last.items.push({ o, i });
    else out.push({ group: o.group, items: [{ o, i }] });
  });
  return out;
}

const option = <T extends string | number>({ o, i }: Indexed<T>) => (
  <option key={i} value={i}>
    {o.label}
  </option>
);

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
      {grouped(options).map(({ group, items }) =>
        group ? (
          <optgroup key={items[0].i} label={group}>
            {items.map(option)}
          </optgroup>
        ) : (
          items.map(option)
        ),
      )}
    </select>
  );
}
