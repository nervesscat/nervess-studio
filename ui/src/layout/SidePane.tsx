import { useEffect, useRef, type KeyboardEvent, type ReactNode } from "react";

interface Props {
  side: "left" | "right";
  open: boolean;
  width: number;
  label: string;
  keys: string;
  scope: string;
  /** A narrow window opens the pane over the centre as a drawer: it takes focus, keeps Tab inside and closes on Escape. */
  drawer?: boolean;
  /** Behind a drawer covering it: unreachable until the drawer closes. */
  covered?: boolean;
  onToggle: () => void;
  children: ReactNode;
}

const FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

function focusables(root: HTMLElement): HTMLElement[] {
  return [...root.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((el) => {
    if (el.closest("[inert]")) return false;
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== "hidden";
  });
}

/** A collapsible side pane; collapsed it is a thin rail with its name, click to reopen. */
export function SidePane({ side, open, width, label, keys, scope, drawer = false, covered = false, onToggle, children }: Props) {
  const rail = useRef<HTMLButtonElement>(null);
  const closePane = useRef<HTMLButtonElement>(null);
  const pane = useRef<HTMLElement>(null);
  const wasDrawerOpen = useRef(drawer && open && !covered);

  // A drawer covers the centre: move focus into it when it opens, and give it back to the rail
  // that opens it when it closes, so Tab acts on what is on screen instead of behind the drawer.
  useEffect(() => {
    const openDrawer = drawer && open && !covered;
    if (openDrawer && !wasDrawerOpen.current) (closePane.current ?? pane.current)?.focus({ preventScroll: true });
    else if (!openDrawer && wasDrawerOpen.current && drawer && !open && !covered) rail.current?.focus({ preventScroll: true });
    wasDrawerOpen.current = openDrawer;
  }, [drawer, open, covered]);

  if (!open) {
    return (
      <button
        ref={rail}
        className={`side-rail side-rail-${side}`}
        title={`Show ${label.toLowerCase()} (${keys})`}
        aria-hidden={covered || undefined}
        inert={covered || undefined}
        onClick={onToggle}
      >
        <span>{label}</span>
      </button>
    );
  }

  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    if (!drawer) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onToggle();
      return;
    }
    if (e.key !== "Tab") return;
    const root = e.currentTarget;
    const list = focusables(root);
    if (!list.length) {
      e.preventDefault();
      root.focus({ preventScroll: true });
      return;
    }
    const first = list[0];
    const last = list[list.length - 1];
    const active = document.activeElement;
    const atFocusable = list.includes(active as HTMLElement);
    if (e.shiftKey) {
      if (active === first || !atFocusable) {
        e.preventDefault();
        last.focus({ preventScroll: true });
      }
    } else if (active === last || !atFocusable) {
      e.preventDefault();
      first.focus({ preventScroll: true });
    }
  };

  return (
    <aside
      ref={pane}
      className={`side-pane side-pane-${side}`}
      style={{ width }}
      data-scope={scope}
      tabIndex={-1}
      aria-hidden={covered || undefined}
      inert={covered || undefined}
      onKeyDownCapture={drawer ? onKeyDown : undefined}
    >
      <button ref={closePane} className="pane-close icon-btn" title={`Hide ${label.toLowerCase()} (${keys})`} onClick={onToggle}>
        {side === "left" ? "‹" : "›"}
      </button>
      {children}
    </aside>
  );
}
