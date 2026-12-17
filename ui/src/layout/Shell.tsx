import { useLayoutEffect, useRef, type ReactNode } from "react";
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
import { useNarrow } from "./useNarrow";
import { latestWidePanes } from "./workspaceController";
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

/**
 * The studio window: the menu bar (the desktop shell has native menus instead), transport; browser | playlist over the editor tabs | action log;
 * a status line below. Splitters resize, double-click collapses; sizes persist per browser.
 */
export function Shell({ transport, browser, playlist, editors, log }: Props) {
  const ui = useStudio((s) => s.ui);
  const setUi = useStudio((s) => s.setUi);
  const drawer = useStudio((s) => s.drawer);
  const setDrawer = useStudio((s) => s.setDrawer);
  const togglePane = useStudio((s) => s.togglePane);
  const start = useRef(0);
  // Browser left and log right, or swapped (row-reverse keeps the panes' order in the DOM).
  const swapped = useDock((s) => s.swapped);
  const br = dockSide("browser", swapped);
  const lg = dockSide("log", swapped);
  const centre = useRef<HTMLDivElement>(null);
  const narrow = useNarrow();
  // A narrow window keeps the centre's full width: the wide layout's panes show as transient
  // drawers over the centre, one at a time, never saved over the wide layout flags. Widening
  // restores the latest saved wide layout for this workspace (another tab may have changed it).
  const wasNarrow = useRef(narrow);
  useLayoutEffect(() => {
    if (narrow === wasNarrow.current) return;
    wasNarrow.current = narrow;
    const s = useStudio.getState();
    if (s.drawer !== null) setDrawer(null);
    if (narrow) return;
    const back = latestWidePanes();
    if (back && (back.browserOpen !== s.ui.browserOpen || back.logOpen !== s.ui.logOpen)) setUi(back);
  }, [narrow, setDrawer, setUi]);
  const activeDrawer = narrow ? drawer : null;
  const browserOpen = narrow ? activeDrawer === "browser" : ui.browserOpen;
  const logOpen = narrow ? activeDrawer === "log" : ui.logOpen;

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
          drawer={narrow}
          covered={!!activeDrawer && activeDrawer !== "browser"}
          onToggle={() => togglePane("browser")}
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
        <div className="studio-centre" ref={centre} aria-hidden={!!activeDrawer || undefined} inert={!!activeDrawer || undefined}>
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
          drawer={narrow}
          covered={!!activeDrawer && activeDrawer !== "log"}
          onToggle={() => togglePane("log")}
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
