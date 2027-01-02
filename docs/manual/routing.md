# Routing and delay compensation

How signals travel between channels, and how the studio keeps them in time.

## Channels

| Channel | Plays | Goes to |
| --- | --- | --- |
| Instrument track | its MIDI clips through its instrument | its output: a group, or the master |
| Audio track | its audio clips | its output: a group, or the master |
| Group (folder / bus) | everything routed into it: the tracks inside it, plus sends to it | its own output: a group, or the master |
| Return | only what is sent to it | the master |

Every channel runs its effect chain, then its **stereo tools**, then its fader and pan. Groups
nest: a group can sit inside another group, but never inside itself or one of its own groups.

## Output

A track's output is the group it sits in. Set it by dragging tracks into a group in the
[playlist](playlist.md) (folder tracks fold with Alt+G), with the **→ Master / → group** select
under each [mixer](mixer.md) strip's buttons, or with an output dot in the routing matrix.

## Sends

A send copies a channel's signal into a return or a group, at its own level, either
**post-fader** (after the fader and pan: it follows the fader, the default) or **pre-fader**
(after the effects, before the fader: a fader move leaves the send alone, e.g. a cue mix or a
reverb that stays when the dry signal is faded out). A muted channel feeds no sends; a soloed
return keeps every channel sending to it, so its wet signal is heard alone. Return tracks do
not send.

## Sidechains

An effect that listens to a key (compressors, gates, expanders, some filters) can take it from
any other track, group or return: the key is that channel's signal after its effects and
before its fader. Pick it with the **Key** select in the effect's [rack](device-rack.md) card
(*Own input* listens to the effect's own signal), or ask an agent (`execute` with `set_sidechain`).

## Feedback is refused

A route that would feed a signal back into itself (two tracks keying each other, a track
keying from the group it plays into, a group sending into a group inside it) is rejected with
the loop it would close, e.g. *that would feed a signal back into itself: Kick → Bass → Kick*.
A loop already in a project from an older version is left as it is: the key that closes it is
heard as silence, and any other edit still works.

## Stereo tools

On every strip, and the master, after the effects and before the fader:

| Control | Does |
| --- | --- |
| **ØL** / **ØR** | Flip the polarity of the left / right side (e.g. a snare bottom mic against the top). |
| **Mo** | Sum to mono. On the master: hear the whole mix in mono. |
| Width knob | 0 % mono, 100 % as it is, 200 % double the side signal. Double-click resets. |

## Track delay

Each channel can be nudged in time by −100 to +100 ms: **Delay…** in its right-click menu, in the
playlist or the mixer (agents: `mix` with `delay_ms`). Its track header then shows it. A
positive delay plays it later. A negative one plays it earlier: delay compensation holds the
rest of the mix back to make room, so a sample that speaks late can be pulled onto the beat.

## Delay compensation

Some devices delay what they play (a lookahead limiter, a linear-phase EQ, an oversampled
distortion, a hosted plugin). Every device reports how much, and the studio lines everything
up, sample-exactly:

- everything that reaches a group, a return or the master arrives together, through any mix
  of groups, sends (pre- or post-fader) and returns;
- a sidechain key arrives together with the signal it keys; when the key is the slow one, the
  keyed track waits for it;
- a device whose latency changes while playing realigns from the next block.

The price is that what you hear trails the transport by the slowest path: the CPU gauge's
tooltip in the [transport bar](transport.md) shows it in ms. Bounces, exports and freezes drop
that delay from the start, so files start on the beat. Agents see each track's latency with
`get_latency`.

## Routing matrix

The **Routing** editor tab (Alt+0) shows the whole routing at once: one row per channel,
indented inside its groups.

| Column | Click |
| --- | --- |
| Output: Master and each group | Route the channel there (one dot per row). Groups it cannot go into are blank. |
| Sends: each return | Add a send (−12 dB, post-fader). On a send: drag, wheel or the arrow keys set its level (Shift: fine), Ctrl-click or Enter types it, double-click resets it, Shift-click flips it pre / post-fader, Alt-click or Delete removes it, as in the mixer. The cell shows the level; *pre* marks a pre-fader send. |
| Sidechain in | The channel's effects that can listen to another track, each with what it listens to: *Own input*, or any track. Blank without such an effect (a compressor, gate or ducker, say). |

## Agents

`get_routing` returns the same graph: each channel's output, inputs, sends in and out and
keys in and out, plus every connection as an edge list. Change it with `set_track_group`,
`group_tracks`, `mix` (sends, stereo tools, track delay) and `set_sidechain`.
