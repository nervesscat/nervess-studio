import { useEffect, useRef, useState, type ReactNode } from "react";
import { useStudio, type BottomTab, type UiState } from "../store";
import { BottomArea } from "./BottomArea";
import { CommandPalette } from "./CommandPalette";
import { HelpOverlay } from "./HelpOverlay";
import { inDesktopShell, MenuBar } from "./menubar/MenuBar";
import { SidePane } from "./SidePane";
import { Splitter } from "./Splitter";
import { StatusBar } from "./StatusBar";
import { dockSide, useDock } from "./dock";
import { dragSize, LIMITS } from "./sizes";
import "./layout.css";

interface Props {
  transport: ReactNode;
  browser: ReactNode;
  playlist: ReactNode;
  editors: Record<BottomTab, ReactNode>;
  log: ReactNode;
}

/** Space the centre keeps when side panes grow. */
const CENTRE_MIN_W = 360;
const CENTRE_MIN_H = 140;
/** Below this width a side pane has no room beside the centre: it opens over it as a drawer. */
const NARROW = "(max-width: 720px)";

function useNarrow() {
  const [narrow, setNarrow] = useState(() => window.matchMedia(NARROW).matches);
  useEffect(() => {
    const mq = window.matchMedia(NARROW);
    const on = () => setNarrow(mq.matches);
    on();
    mq.addEventListener("change", on);
    return () => mq.removeEventListener("change", on);
  }, []);
  return narrow;
}

/**
 * The studio window: the menu bar (the desktop shell has native menus instead), transport; browser | playlist over the editor tabs | action log;
 * a status line below. Splitters resize, double-click collapses; sizes persist per browser.
 */
export function Shell({ transport, browser, playlist, editors, log }: Props) {
  const ui = useStudio((s) => s.ui);
  const setUi = useStudio((s) => s.setUi);
  const start = useRef(0);
  // Browser left and log right, or swapped (row-reverse keeps the panes' order in the DOM).
  const swapped = useDock((s) => s.swapped);
  const br = dockSide("browser", swapped);
  const lg = dockSide("log", swapped);
  const centre = useRef<HTMLDivElement>(null);
  const narrow = useNarrow();
  // A narrow window keeps the centre's full width: the panes start closed when it becomes narrow,
  // and they open over the centre one at a time, so the other never covers the one just asked for.
  const wasNarrow = useRef(false);
  const shown = useRef({ browser: ui.browserOpen, log: ui.logOpen });
  // What the wide window had open before a narrow one closed the panes, so widening gives it back
  // instead of leaving the saved layout closed for good.
  const wide = useRef({ browser: ui.browserOpen, log: ui.logOpen });
  useEffect(() => {
    if (narrow) {
      if (!wasNarrow.current) {
        wide.current = { browser: ui.browserOpen, log: ui.logOpen };
        setUi({ browserOpen: false, logOpen: false });
      } else if (ui.browserOpen && ui.logOpen) {
        setUi(!shown.current.browser ? { logOpen: false } : { browserOpen: false });
      }
    } else if (wasNarrow.current) {
      const back = { browserOpen: wide.current.browser, logOpen: wide.current.log };
      if (back.browserOpen !== ui.browserOpen || back.logOpen !== ui.logOpen) setUi(back);
    }
    wasNarrow.current = narrow;
    shown.current = { browser: ui.browserOpen, log: ui.logOpen };
  }, [narrow, ui.browserOpen, ui.logOpen, setUi]);
  // A narrow window before the effect has closed the wide store state is not a drawer yet: keep
  // the panes closed so resizing/mounting does not flash or take focus into a pane.
  const panesHidden = narrow && !wasNarrow.current;
  const inDrawerMode = narrow && wasNarrow.current;
  const browserOpen = !panesHidden && ui.browserOpen;
  const logOpen = !panesHidden && ui.logOpen;
  // The narrow drawer covering the centre (one pane at a time).
  const drawer = inDrawerMode ? (browserOpen ? "browser" : logOpen ? "log" : null) : null;

  const resize = (key: keyof typeof LIMITS, sign: 1 | -1, room: () => number) => ({
    onStart: () => (start.current = ui[key]),
    onDrag: (d: number) => setUi({ [key]: dragSize(start.current, d, sign, LIMITS[key], room()) } as Partial<UiState>),
  });
  const width = () => window.innerWidth;
  const sideRoom = (other: number) => () => width() - other - CENTRE_MIN_W;

  return (
    <div className="studio">
      {!inDesktopShell() && <MenuBar />}
      <header className="area-transport" data-scope="transport">
        {transport}
      </header>
      <div className={`studio-main${swapped ? " is-swapped" : ""}`}>
        <SidePane
          side={br.side}
          open={browserOpen}
          width={ui.browserWidth}
          label="Browser"
          keys="F8"
          scope="browser"
          drawer={inDrawerMode}
          covered={!!drawer && drawer !== "browser"}
          onToggle={() => setUi({ browserOpen: !ui.browserOpen })}
        >
          {browser}
        </SidePane>
        {browserOpen && (
          <Splitter
            axis="x"
            title="Drag to resize, double-click to hide"
            {...resize("browserWidth", br.grow, sideRoom(logOpen ? ui.logWidth : 0))}
            onDoubleClick={() => setUi({ browserOpen: false })}
          />
        )}
        <div className="studio-centre" ref={centre} aria-hidden={!!drawer || undefined} inert={!!drawer || undefined}>
          <main className="area-playlist" data-scope="playlist" tabIndex={-1}>
            {playlist}
          </main>
          {ui.bottomOpen && (
            <Splitter
              axis="y"
              title="Drag to resize, double-click to hide"
              {...resize("bottomHeight", -1, () => (centre.current?.clientHeight ?? 600) - CENTRE_MIN_H)}
              onDoubleClick={() => setUi({ bottomOpen: false })}
            />
          )}
          <div className="area-editor" style={ui.bottomOpen ? { height: ui.bottomHeight } : undefined}>
            <BottomArea panels={editors} />
          </div>
        </div>
        {logOpen && (
          <Splitter
            axis="x"
            title="Drag to resize, double-click to hide"
            {...resize("logWidth", lg.grow, sideRoom(browserOpen ? ui.browserWidth : 0))}
            onDoubleClick={() => setUi({ logOpen: false })}
          />
        )}
        <SidePane
          side={lg.side}
          open={logOpen}
          width={ui.logWidth}
          label="Action log"
          keys="F10"
          scope="log"
          drawer={inDrawerMode}
          covered={!!drawer && drawer !== "log"}
          onToggle={() => setUi({ logOpen: !ui.logOpen })}
        >
          {log}
        </SidePane>
      </div>
      <StatusBar />
      <HelpOverlay />
      <CommandPalette />
    </div>
  );
}
