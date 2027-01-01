# Your taste

Everything you and agents do in the studio lands in the [action log](action-log.md). The studio
reads it back to learn your **taste**: what you keep and what you throw out, where you leave
the knobs, how you mix, what you said, and what you did with agents' edits. Agents read this
before they make music for you. You see it, and correct it, in the **Taste profile** tab.

Nothing leaves your machine. The log, what is learnt from it and your corrections live in the
data folder (`actions.jsonl`, `taste_corrections.json`).

## What is learnt

| Area | From |
| --- | --- |
| Project | Tempo, time signature, key and the scale you write in, from projects as you left them. |
| Mix | Track and master levels, stereo width (how far off centre, how many tracks), effects per track, your usual chains, how wet your reverbs are. |
| Sounds | Per device: how often it is added and kept, removed or undone (so *prefer* or *avoid*), where its parameters settle on the devices you keep, which presets you keep. |
| Parts | Per role read from track names (bass, lead, pad, drums…): instrument, chain, level, note range. |
| Agents | How each agent's edits fared: kept, adjusted, reverted, undone. Also how you change agents' values afterwards ("you turn agents' reverb mix down: 0.5 → 0.3"). |
| What you said | Feedback in your words, from the action log's Taste view or an agent you told. |

Recent work counts more: evidence halves in weight every 30 days, counted back from your last
action. A habit you have changed shows the new way first, and the all-time figures still
remember the old one. A studio left unused for months does not fade. Each fact carries its
evidence (how many projects, devices or edits it rests on) and a confidence: **low**, **med**
or **high**.

## The Taste profile tab

The editor area's **Taste profile** tab (Alt+9) lists every fact agents read, grouped by area.

| Part | Use |
| --- | --- |
| Learn from | **Everything**, **This project**, or **Genre: …** (the projects you tagged with it). |
| Genre | Tag the open project with a genre (Enter). Clear it to untag. |
| A fact's name | Click for why it holds: the figures behind it, and what was learnt under a pin. |
| Pin | Set a value of your own (a number such as `124`, or a word such as `A minor`, `prefer`, `avoid`), with an optional note. A pin holds whatever the log says, and agents read it first. |
| Unpin | Go back to what was learnt. |
| Forget | Agents stop reading this fact. Forgetting a device forgets its parameters, presets and adjustments too. The log is kept; **Restore** in the Forgotten list brings the fact back. |
| Reset | Learn only from what you do from now on. Pins stay. |
| Export | Download what was learnt, with your corrections, as one JSON file. |
| Delete… | Delete the whole action log and everything learnt from it, after showing how many entries go. This cannot be undone. |

The action log's own **Taste** view shows how agents' recent edits fared and takes feedback in
your words. To stop logging altogether, or to forget a time range, use the action log's
**Logging** switch and **Forget…**.

## What agents do with it

Agents call `get_taste` for the facts in a few lines, `explain_taste` for why one holds, and
`suggest_from_taste` for starting points for a part or a device (your pins first). With
`apply_taste`, `create_track` and `add_effect` fill what the agent leaves out from your taste:
the instrument, level and pan you use for the part, and parameters where you leave them. They
change your profile (`correct_taste`) or export or delete it (`taste_data`) only when you ask.
The [MCP reference](mcp/README.md) lists the tools.

From the shell: `nervess log brief <log>` prints the facts, `nervess log explain <log> <key>`
why one holds, and `nervess log taste <log>` the whole profile.
