# Action log

The right pane (F10 or Ctrl+Shift+L toggles it): everything that happened in the studio, newest
first, from you and from agents. It is the studio's memory of who did what, and what agents
read to learn your taste.

The log lives in `<data dir>/actions.jsonl`, one JSON line per action, across sessions and
projects. The panel shows the last 400 entries, refreshed after every project change and every
4 seconds.

## What is logged

| Kind (filter button) | Entries |
| --- | --- |
| **Edits** | Every command that changed the project, with actor (you or an agent's name) and source (`ui`, `mcp`, `api`, `script`). A batch logs one entry per command. |
| **Undo** | Undo and redo. |
| **Events** | Non-edits that say something about taste: `play`, `stop`, `seek`, `loop`, `solo_listen`, `audition`, `device_browse`, `preset_browse`, `preset_load`, `midi_import`, `audio_import`, `project_open`, `project_saved`, `render`, `export_midi`, plus `session_start`, `session_end`, `project_loaded`. |
| **Rejected** | Commands the studio refused, with the reason. |

## The panel

| Part | Use |
| --- | --- |
| ↶ ↷ | Undo / redo. |
| ⇩ | Download the entries shown (after filtering) as a `.jsonl` file. |
| Count | Entries shown. |
| Stats line | Edits by you and by each agent over the loaded entries, and **undone**: agent edits you undid right away (the clearest "not my taste" signal). |
| Actor menu | Everyone, Human, All agents, or one agent by name. |
| Filter… | Text filter over the readable line (Esc clears). |
| Kind buttons | Toggle Edits / Undo / Events / Rejected; Alt-click shows only that kind. |

Each row: time, actor (`you` or the agent's name), and the action in words ("Poly Cutoff →
2.4 kHz", "Added 3 notes to … (C4 E4 G4)"). Consecutive repeats (a knob turned several times) fold
into one row with `×n`, and one edit of many notes, clips or tracks is one row too
("Removed 12 clips"; its tooltip names them). Hover a row for its sequence number, actor, source and any error.
Click a row to select what it refers to (track, clip or device).

## Undo and agents

Undo and redo work on one shared history of the open project (up to 500 steps). Ctrl+Z undoes
the most recent step, whoever made it: yours or an agent's. An agent's batch of commands is one
step. Opening or creating a project clears the history (the log keeps everything).
