# QA journeys: the app as a first-time producer uses it

A running log of end-to-end journeys run against the real app: the studio server with the built
UI (`ui/dist`), driven in Chromium with Playwright the way a producer would use it. Each bug
found gets a failing test (a Playwright spec under `ui/e2e/` or a Rust test) and its own PR.
The cross-cutting test layer itself is described in [QA_REPORT.md](QA_REPORT.md).

Setup: `cargo build -p studio-server`, `cd ui && pnpm build`, then
`target/debug/nervess-studio --port 7400 --data <tmp> --ui ui/dist` (no sound card: the studio
plays on a silent clock) and Playwright scripts against `http://127.0.0.1:7400`.

## Journeys

| Journey | Result | Notes |
| --- | --- | --- |
| Open each demo; play, stop, seek, loop | Pass, after #765 | All six open in about 1.6 s and play. Space toggles play, the ruler seeks (also while playing), Ctrl+L loops bars 1–5 and the playhead wraps. Before #765 a first-time user could not find the demos: File ▸ Open only took a typed path. |
| Make a beat from an empty project | Pass, after #698 | Drum Machine and Acid from the browser (double-click), New pattern + 14 steps on the drum face, a clip by double-click, four notes in the piano roll, a preset by double-click (17 params, one undo), Delay on the bass, faders and pan. Undo ×3 / redo ×3 by keys restore the project exactly. Before #698 the second instrument froze the whole studio (deadlock). |
| Save, reload, check identical | Pass | Ctrl+S ▸ name ▸ Enter, then new project and File ▸ Open: the project is identical apart from `revision` and `can_undo`. |
| Record MIDI | Pass (computer keyboard), after #1000 | Arm, ⌨, record (1-bar count-in), A S D F, Space: four notes land in one clip at the right beats. No MIDI hardware or ALSA sequencer in the test container; the MIDI-port path is covered by `studio-server` `io_tests` with `studio_io::fake::FakeMidi`. The Input panel said "Built without hardware input support": no build a human runs had MIDI input (fixed in #1000). |
| Import an audio file and edit it | Partial | File ▸ Import: a 3 s WAV becomes an audio track with a 6-beat clip (120 BPM). Move, split, duplicate and trim work. There are no UI controls for gain, fades, reverse or normalise yet; the commands exist (`SetAudioClipProps`), and the audio editor is in progress in #679. |
| Export a WAV | Pass, after #767 #927 | 1 bar + 2 s tail → a 4.0 s 24-bit 48 kHz file, peak −4.6 dB (checked by reading the file); the Rainy Window demo → 130.78 s = its 128.78 s plus the tail, peak −1.0 dB, in 5 s. The result line showed the path as `…/Untitled.wav/` (#767), and a project saved as "qa-beat" was still called Untitled, so Export suggested `Untitled.wav` (#927). |
| Keyboard only | Pass, after #802 | Ctrl+K palette: "add instrument track", "acid", "add delay", "save", "export", "play" all find the right command. There was no key for a new clip, and "new clip" in the palette added an instrument preset track instead; N / Insert now make a clip at the playhead (#802). Notes go in from the keyboard by recording with ⌨; the piano roll has no step entry. |
| 1366x768 window (and 1280x720, resized live while playing) | Pass, after #662 #686 #766 #768 #1023 | Mixer strip names were squashed to 2–7 px (also at the default 1600x1000), the transport ran off the right edge (the master knob, master meter and help could not be reached), and the action-log header wrapped its words, then spilled over the row below. |
| MCP client while the UI is open | Pass | `create_track`, `write_drums`, `add_effect`, `update_track` and `undo` over `/mcp` all show up in the open UI within one frame (track headers, mixer fader value). The agent panel lists the session's edits. |
| Tracks and groups | Pass, after #951 | Rename by double-click, Delete track from the header menu and one undo (project identical), tempo up while playing. Duplicating a group made an empty group between the group and its tracks (#951). |
| Monkey: 250 random clicks on every visible control, every bottom tab | Pass | No console errors. Two runs on an earlier main froze the page (the renderer stopped answering) after grouping, folding and duplicating a track, then Mute; a run with the JS debugger attached on a later main did not reproduce it. |
| Responsiveness | Pass | Chiptune demo (7 tracks, 186 clips): 60 fps idle and while playing (worst frame 22 ms with a cargo build running), 20 wheel scrolls in about 1 s. |

## Bugs found

| Bug | Test | Fix |
| --- | --- | --- |
| An edit landing while the live-input loop polled deadlocked the studio for good (lock order: audio → live in `AppState::changed`, live → audio in `Live::status`) | `io_tests::an_edit_while_the_input_loop_polls_does_not_deadlock` | #698 |
| Mixer strip names squashed to 2–7 px at the default editor height and on a laptop | `ui/e2e/mixer-fit.spec.ts` | #662 |
| Action log header broke "Action log" / "Logging on" over two lines | `ui/e2e/action-log-header.spec.ts` | #686 |
| …then its second row of tools spilled over the per-actor counts | same spec, extended | #768 |
| No way to find the demo songs from the app | `ui/e2e/demos.spec.ts` | #765 |
| Transport wider than a 1366/1280 window: master knob, meter and help unreachable | `ui/e2e/transport-fit.spec.ts` | #766 |
| File paths drawn as `…/song.wav/` (rtl ellipsis moved the leading slash) | `ui/e2e/file-paths.spec.ts` | #767 |
| A stray "Preset type" caption under the Presets toolbar's tabs | `ui/e2e/presets-toolbar.spec.ts` | #769 |
| No keyboard way to make a clip; the palette's "new clip" added a track | `ui/e2e/playlist-new-clip-key.spec.ts` | #802 |
| Save as left an Untitled project called Untitled (title bar, export name) | `tests::save_as_names_an_untitled_project_after_its_file` | #927 |
| Duplicating a group made an empty group wedged between the group and its tracks | `duplicating_a_group_copies_the_tracks_inside_it`, `ui/e2e/duplicate-group.spec.ts` | #951 |
| No build a human runs had MIDI or audio input (`hardware` was not a default feature) | `ui/e2e/input-hardware.spec.ts` | #1000 |
| At 1280x720 the seven editor tabs broke "Piano roll", "Device rack" and "MIDI monitor" over two lines | `ui/e2e/bottom-tabs-fit.spec.ts` | #1023 |
| Ctrl+R twice quickly left the studio recording (the second toggle saw "idle" while the first start was in flight) | `store.test.ts`, `ui/e2e/record-double-press.spec.ts` | #1060 |
| Ctrl+L twice quickly always left the loop on (the second toggle read the loop before the first change came back) | `ui/e2e/loop-double-press.spec.ts` | #1092 |
| The menu bar's Alt+letter took panel keys: Alt+H opened Help instead of Humanise in the piano roll, Alt+R took ripple | `pianoroll-quantize.spec.ts`, `ripple.spec.ts` | #1091 |

Main was red twice during the run from crossing merges (new instruments missing from the
sound-quality OPEN list; the golden-fixture test destructuring every audio-clip field); both
were fixed by other PRs (#722, #726, #739) before these landed.

## Seen, not fixed yet

- The command palette ranks "Previous track" above "Add track: Instrument" for "track".
- The agent panel keeps showing the last MCP session's edits, struck through, after a new
  project is opened.
- The page froze once after a long random-click run (above); not reproduced since.
- On a machine without an ALSA sequencer, libasound prints a few lines to stderr each time ports are rescanned.
