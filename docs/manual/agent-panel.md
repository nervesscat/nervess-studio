# Agent panel, inbox and Ask the agent

Three places where you and a connected agent meet. They sit in the right pane, stacked above
the [action log](action-log.md): the **Agent inbox** on top, then the **Agent** panel, then the
log. F10 (or Ctrl+Shift+L) shows or hides the whole pane. To connect an agent, see
[Agents (MCP)](mcp.md).

## Agent panel

What the connected agent is doing, live, with its newest edits for you to accept or reject.
Alt+5 unfolds it (opening the right pane if it is hidden), or folds it when it shows; clicking
its title does the same. Folded or not is remembered in this browser.

### Title

| Part | Meaning |
| --- | --- |
| Dot | Lit while an agent acted in the last 20 seconds. |
| **Agent** and a name | The agent that acted last; *name working…* while the dot is lit. |
| **1 proposal** | Edits are waiting for your verdict (shown while the panel is folded; open, the proposal itself is there). |

### The proposal

When the agent's newest edits are on top of the undo stack and you have not accepted them yet,
a strip reads ***agent* proposes *n* edits** (*in m steps* when an undo step holds several
edits) with how long ago:

| Button | What it does |
| --- | --- |
| **Accept** | Keeps the edits and marks them reviewed: they are never part of a proposal again (remembered in this browser). Logged as an `agent_accepted` event. |
| **Reject** | Undoes exactly the proposal's steps, after checking again that they are still on top of the undo stack (if not, it says why and changes nothing). Logged as an `agent_rejected` event; a toast confirms. |

There is at most one proposal: the newest agent turn on top of the stack. If you edit after the
agent, or another agent's turn sits on top, its turn can no longer be rejected from here (the
grey **Reject** says why); undo it from the action log or with Ctrl+Z instead.

### The feed

The agent's actions, newest first, grouped into **turns**: one agent's consecutive actions,
until you edit, undo or redo, or a project is opened (playing, stopping, seeking, auditioning
and other non-edits do not end a turn), or until it is quiet for three minutes.
Each turn's header shows the agent, how long ago, *k/n edits applied* (or how many actions,
if it made no edits) and its state:

| State | Meaning |
| --- | --- |
| **proposed** | The current proposal. |
| **accepted** | On top of the undo stack and accepted. |
| **applied** | Some of it is applied, but newer edits sit on top of it. |
| **undone** | None of its edits is applied any more. |
| **no edits** | It only read, rendered, analysed or listened. |

Each line is the action in words, as in the action log, with the tool or command name on the
right. The mark in front says ● applied (on the undo stack), ○ undone, · not an edit. Hover a
line for its log number, time, source and any error; hover a header for the turn's times.
**+n more** unfolds a turn's remaining lines. The 30 newest turns are shown.

The panel reads the action log, so it shows what agents did through MCP or the HTTP API, in
this studio, from any client.

## Agent inbox

Requests to agents, in words. Type in *Ask an agent… (Enter)* and press Enter to post (Esc
leaves the box, the words stay); the menu next to it ties the request to a track, or **Any track**. The title
counts the **open** requests.

The list shows open requests first, oldest first (the order agents take them), then handled
ones, newest first, each with its number, track and text. When an agent handles one, its name
and reply appear under the request, and a toast shows the reply wherever you are looking.
A request written while another song was open says so (**in Night Drive**), to you and to the agent.
The **×** on an open request takes it back: it leaves the inbox and its words return to the box, to
be changed and sent again.

## When an agent opens another song

An agent can start or open a song, which takes the place of the one on screen. A message says which
agent did it. If you had unsaved changes it stays until you click it away: they were autosaved, and
**Unsaved work…** opens the list to get them back from.

## Ask the agent

Ctrl+Shift+A (also in the [command palette](window.md#command-palette), and in text fields)
opens a box anywhere in the window. It posts to the same inbox, tied to the selected track, so
"make this darker" has a "this". Enter sends, Shift+Enter starts a new line, Esc (or a click
outside) closes; Ctrl+Shift+A again closes it too.

## Commands, undo and the log

- Accept and Reject are not edits: they are events in the action log. Reject is plain undo, so
  the rejected edits count as undone in what agents learn of your taste.
- Inbox requests and replies are not edits either: they are `agent_request`,
  `agent_request_withdrawn` and `agent_request_handled` events in the action log, and the inbox is read from the log, so it
  survives restarts. Requests and replies are at most 2000 characters.

## What an agent sees

- [`inbox`](mcp/inbox.md) lists open requests (`include_handled` adds the answered ones), and
  the resource `studio://inbox` holds the open ones; [`inbox_done`](mcp/inbox_done.md) marks one
  handled with the reply you see. The studio's instructions to agents tell them to check the
  inbox.
- Your verdicts are in the action log: [`read_actions`](mcp/read_actions.md) shows the
  `agent_accepted` and `agent_rejected` events; [`recent_feedback`](mcp/recent_feedback.md) and
  [`taste_profile`](mcp/taste_profile.md) report which agent edits were undone or kept.
- Agents do not see the panel itself.
