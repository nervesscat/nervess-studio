# Adding a UI panel

The UI (`ui/`, React 19 + TypeScript + Vite + zustand) is a dense, keyboard-driven studio window.
Each panel lives in its own folder under `ui/src/panels/<Panel>/`; shared widgets live in
`ui/src/components/`. A panel reads the project from the store, edits it only by sending
commands, and registers its own keyboard shortcuts.

Existing panels to copy from: `Mixer` (small and complete), `DeviceRack` (parameters from
`ParamInfo`), `PianoRoll` and `Playlist` (canvas editors), `ActionLog`, `Browser`, `Transport`.

## The folder

```
ui/src/panels/Sampler/
  index.tsx        export function Sampler(): the panel component
  helpers.ts       pure logic: geometry, commands to send, formatting (no React, no DOM)
  helpers.test.ts  vitest tests of the helpers
  sampler.css      the panel's styles, imported by index.tsx
```

Keep logic in pure modules (`helpers.ts`, `geometry.ts`, `edit.ts`...) and test those: the
existing panels test their helpers, not their components. Use the theme's CSS variables
(`ui/src/theme.css`) rather than fixed colours.

## Reading the project: the store

`ui/src/store.ts` exports `useStudio`, a zustand store. Select only what the panel uses, so it
re-renders only when that changes:

```tsx
import { useStudio } from "../../store";

export function Sampler() {
  const project = useStudio((s) => s.project);              // null until the socket delivers it
  const selectedTrack = useStudio((s) => s.selectedTrack);
  const devices = useStudio((s) => s.devices);              // DeviceInfoWithPresets[] from /api/devices
  const run = useStudio((s) => s.run);
  const note = useStudio((s) => s.note);
  const select = useStudio((s) => s.select);
  if (!project) return null;
  // ...
}
```

What the store holds: `project` (replaced whole on every `{type:"project"}` socket message;
never edit it locally), `devices`, the shared selection (`selectedTrack`, `selectedClip`,
`selectedDevice`, `selectedClips`, changed with `select({...})`), `transport`, `ui` (layout,
persisted in localStorage through `setUi`), `dialog` and `error`. Outside React (event handlers,
shortcuts), read it with `useStudio.getState()`. For the playhead between transport reports call
`currentBeat()` from an animation frame.

## Editing: commands, never mutation

Every edit is a command (see [adding-a-command.md](adding-a-command.md)). The store's `run`
sends one or more as **one undo step**, and the new project comes back over the socket:

```tsx
const created = await run(
  { type: "add_track", name: "Sampler 1", kind: "instrument", color: null, index: null },
);
const trackId = created[0]?.[0]; // ids each command created, as studio-core's Outcome
```

- Send several related commands in one `run(...)` call (a drag that moves several clips, a
  preset that sets many parameters) so one undo takes them all back.
- While dragging, show the value locally and send the command on release (`ParamControl` has
  `onChange` for the live value and `onCommit` for the command), so a knob turn is one undo step,
  not hundreds.
- `run` reports failures in `useStudio.getState().error` (shown as a toast); it never throws.
- For things that are not edits but say something about taste (auditioning a note, soloing to
  listen, stepping through presets), call `note(what, detail)`, or `noteEvent` /
  `noteEventThrottled` from `ui/src/components` for frequent ones. They go to `/api/event` and
  into the action log. The mixer, for example, logs `solo_listen` when a solo turns on.

## Talking to the studio: `api/client.ts`

Panels mostly need only the store. For anything else, `ui/src/api/client.ts` exports `api`:
`project`, `execute`, `undo`, `redo`, `devices`, `actions` (the action log), `transport`,
`event`, `files.{current, recent, autosaves, new, open, save, saveAs}`, `importMidi`,
`importAudio`, `exportMidi`, `exportWav`. Each returns a promise and throws an `Error` with the
server's `{error}` message on failure. Meter frames arrive in the `meters` object
(`meters.latest`, `meters.at`) and should be read from `requestAnimationFrame` (see
`onFrame` in `ui/src/components/ticker.ts`), not put in React state. A new endpoint goes in
`api` here, with its types in `api/types.ts`.

## Types: `api/types.ts` mirrors Rust

`ui/src/api/types.ts` mirrors `studio-core` (`Project`, `Track`, `Bus`, `Device`, `Clip`,
`ClipContent`, `Note`, `NoteSpec`, `Marker`) and `studio-device` (`ParamInfo`, `DeviceInfo`,
`Unit`). If the panel needs a field the model does not have, change the Rust model and
`types.ts` together in one PR. Never hardcode a device's parameters: lay them out from
`DeviceInfo.params` (`id`, `name`, `min`, `max`, `default`, `unit`, `choices`, `group`) with
`ParamControl` from `ui/src/components`, which picks a knob, toggle or select from the unit.

## Shortcuts

`ui/src/shortcuts/` is one registry for every key. A panel registers its keys under its
**scope** while it is mounted, with `useShortcuts`, and they win while focus is inside an
element whose `data-scope` is that scope:

```tsx
import { useShortcuts, type Shortcut } from "../../shortcuts";

const shortcuts: Shortcut[] = [
  { keys: "Delete", label: "Remove the selected sample", group: "Sampler", run: () => remove() },
  { keys: ["ArrowUp", "K"], label: "Previous sample", group: "Sampler", repeat: true, run: () => step(-1) },
];
useShortcuts("sampler", shortcuts);
```

`Shortcut` has `keys` (one combo or several, like `"Ctrl+Shift+Z"`), `label` (for the cheat
sheet and the command palette), `run`, and optional `inInputs` (also fire in text fields),
`repeat` (fire on key repeat) and `group`. Global keys are in `ui/src/shortcuts/global.ts`.
Name the scope and group in `ui/src/layout/keymap.ts` (`SCOPE_LABELS`, `GROUP_ORDER`) so the
help overlay (`?`) lists them in order. Every registered shortcut also shows up in the
command palette (Ctrl+K) automatically.

## Putting the panel in the window

The window is `Shell` (`ui/src/layout/Shell.tsx`): the transport bar on top, the browser pane
on the left, the playlist over the bottom editor area in the centre, the action log pane on the
right, the status bar below. `App.tsx` fills its slots:

```tsx
<Shell
  transport={<TransportBar />}
  browser={<Browser />}
  playlist={<Playlist />}
  editors={{ pianoroll: <PianoRoll />, mixer: <Mixer />, rack: <DeviceRack /> }}
  log={<ActionLog />}
/>
```

The usual place for a new editor is a **bottom tab**. Adding one touches four files:

1. `ui/src/store.ts`: add the id to `BottomTab`:
   `export type BottomTab = "pianoroll" | "mixer" | "rack" | "sampler";`
2. `ui/src/layout/BottomArea.tsx`: add a row to `TABS` (id, label, the key shown on the tab):
   `{ id: "sampler", label: "Sampler", keys: "F4" },`. `BottomArea` keeps every tab mounted
   (hidden when not shown) and wraps each in an element with `data-scope={id}`, which is the
   scope your `useShortcuts` call should use.
3. `ui/src/App.tsx`: add it to `editors`: `{ ..., sampler: <Sampler /> }` (TypeScript will
   insist, since `editors` is a `Record<BottomTab, ReactNode>`).
4. `ui/src/shortcuts/global.ts`: a key that shows it, next to the F6/F7/F9 ones:
   `{ keys: "F4", label: "Sampler", group: "View", run: () => showTab("sampler") }`
   (widen `showTab`'s parameter type to `BottomTab`).

If a layout preset should open it, see `layoutPatch` in `ui/src/layout/presets.ts`. A panel
that is not an editor tab (a new side pane or a dialog) changes `Shell` itself or opens through
the store's `dialog`; look at `SidePane` and `CommandPalette` for each.

## Checks

From `ui/`:

```sh
pnpm typecheck
pnpm vitest run src/panels/Sampler/helpers.test.ts
```

No dev server or browser is needed unless the work is about how something looks. The
Playwright suite in `ui/e2e/` runs in CI (see [testing.md](testing.md)); add a spec there
when the panel has a flow worth guarding end to end (`mixer.spec.ts` is a short one).
