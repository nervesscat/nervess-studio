import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { closeContextMenu, isItem, placeMenu, SEPARATOR, stepIndex, useContextMenu, type MenuEntry, type MenuItem } from "./menu";
import "./contextmenu.css";

export { closeContextMenu, openContextMenu, SEPARATOR, type MenuEntry, type MenuItem } from "./menu";

/** Renders the open context menu (mounted once, in App). */
export function ContextMenuHost() {
  const menu = useContextMenu((s) => s.menu);
  if (!menu) return null;
  return <OpenMenu key={menu.seq} x={menu.x} y={menu.y} items={menu.items} />;
}

const activate = (item: MenuItem) => {
  closeContextMenu();
  item.run?.();
};

function OpenMenu({ x, y, items }: { x: number; y: number; items: MenuEntry[] }) {
  // The highlighted index in each open level; a level past the first is the submenu of the
  // item highlighted in the level before it.
  const [levels, setLevels] = useState<number[]>([-1]);
  const levelsRef = useRef(levels);
  levelsRef.current = levels;
  const root = useRef<HTMLDivElement>(null);

  const entriesAt = (lv: number[], depth: number): MenuEntry[] => {
    let entries = items;
    for (let d = 0; d < depth; d++) {
      const e = entries[lv[d]];
      entries = e && isItem(e) ? (e.items ?? []) : [];
    }
    return entries;
  };

  useEffect(() => {
    const inside = (t: EventTarget | null) => t instanceof Node && !!root.current?.contains(t);
    const onDown = (e: PointerEvent) => !inside(e.target) && closeContextMenu();
    const onScroll = (e: Event) => !inside(e.target) && closeContextMenu();
    const onKey = (e: KeyboardEvent) => {
      // While the menu is open it owns the keyboard: no panel or global shortcut sees the key.
      e.preventDefault();
      e.stopPropagation();
      const lv = levelsRef.current;
      const depth = lv.length - 1;
      const entries = entriesAt(lv, depth);
      const cur = entries[lv[depth]];
      const set = (i: number) => setLevels([...lv.slice(0, depth), i]);
      const enter = (item: MenuItem) => {
        if (item.items) setLevels([...lv, stepIndex(item.items, -1, 1)]);
        else activate(item);
      };
      switch (e.key) {
        case "ArrowDown":
          return set(stepIndex(entries, lv[depth], 1));
        case "ArrowUp":
          return set(stepIndex(entries, lv[depth] < 0 ? 0 : lv[depth], -1));
        case "Home":
          return set(stepIndex(entries, -1, 1));
        case "End":
          return set(stepIndex(entries, 0, -1));
        case "ArrowRight":
          if (cur && isItem(cur) && cur.items && !cur.disabled) enter(cur);
          return;
        case "ArrowLeft":
          if (depth > 0) setLevels(lv.slice(0, depth));
          return;
        case "Escape":
          if (depth > 0) setLevels(lv.slice(0, depth));
          else closeContextMenu();
          return;
        case "Enter":
        case " ":
          if (cur && isItem(cur) && !cur.disabled) enter(cur);
          return;
        case "Tab":
          closeContextMenu();
          return;
      }
    };
    window.addEventListener("pointerdown", onDown, true);
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("blur", closeContextMenu);
    window.addEventListener("resize", closeContextMenu);
    return () => {
      window.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("blur", closeContextMenu);
      window.removeEventListener("resize", closeContextMenu);
    };
    // `items` is fixed for this instance (a new menu remounts it).
  }, []);

  // Each level after the first opens beside the item that holds it.
  const anchors = useRef<(HTMLElement | null)[]>([]);
  const anchorOf = (depth: number) => () => {
    const r = depth > 0 ? anchors.current[depth - 1]?.getBoundingClientRect() : undefined;
    return r ? { x: r.right - 2, y: r.top - 4, alt: r.left + 2 } : { x, y, alt: x };
  };
  const panels = levels.map((highlight, depth) => {
    return (
      <Panel
        key={`${depth}:${levels.slice(0, depth).join(",")}`}
        entries={entriesAt(levels, depth)}
        place={anchorOf(depth)}
        highlight={highlight}
        anchorRef={(el) => (anchors.current[depth] = el)}
        onHover={(i) => {
          const e = entriesAt(levels, depth)[i];
          const next = [...levels.slice(0, depth), i];
          if (e && isItem(e) && e.items && !e.disabled) next.push(-1);
          if (next.join() !== levels.join()) setLevels(next);
        }}
        onPick={(item) => {
          if (item.items) {
            if (levels.length === depth + 1) setLevels([...levels, -1]);
          } else activate(item);
        }}
      />
    );
  });

  return (
    <div ref={root} className="cm-root" onContextMenu={(e) => e.preventDefault()}>
      {panels}
    </div>
  );
}

interface PanelProps {
  entries: MenuEntry[];
  /** Where to open: read once the panel is in the DOM (a submenu needs its parent item's box). */
  place: () => { x: number; y: number; alt: number };
  highlight: number;
  anchorRef: (el: HTMLElement | null) => void;
  onHover: (i: number) => void;
  onPick: (item: MenuItem) => void;
}

function Panel({ entries, place, highlight, anchorRef, onHover, onPick }: PanelProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const { x, y, alt } = place();
    setPos(placeMenu(x, y, el.offsetWidth, el.offsetHeight, window.innerWidth, window.innerHeight, alt));
    // Placed once: a panel at another spot is a new panel (keyed by its path).
  }, []);
  useEffect(() => {
    if (highlight >= 0) ref.current?.querySelector<HTMLElement>(`[data-index="${highlight}"]`)?.scrollIntoView?.({ block: "nearest" });
  }, [highlight]);

  return (
    <div
      ref={ref}
      className="cm-panel"
      role="menu"
      style={pos ? { left: pos.left, top: pos.top } : { left: 0, top: 0, visibility: "hidden" }}
    >
      {entries.map((e, i) =>
        e === SEPARATOR ? (
          <div key={i} className="cm-sep" role="separator" />
        ) : (
          <div
            key={i}
            data-index={i}
            ref={i === highlight ? anchorRef : undefined}
            role="menuitem"
            aria-disabled={e.disabled || undefined}
            aria-haspopup={e.items ? "menu" : undefined}
            className={`cm-item${i === highlight ? " is-active" : ""}${e.disabled ? " is-disabled" : ""}${e.danger ? " is-danger" : ""}`}
            onPointerEnter={() => !e.disabled && onHover(i)}
            onClick={() => !e.disabled && onPick(e)}
          >
            <span className="cm-check">{e.checked ? "✓" : ""}</span>
            <span className="cm-label">{e.label}</span>
            <span className="cm-keys">{e.items ? "▸" : (e.keys ?? "")}</span>
          </div>
        ),
      )}
    </div>
  );
}
