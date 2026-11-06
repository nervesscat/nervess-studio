//! What an agent reads first: the server's instructions, sent with `initialize`.

pub const INSTRUCTIONS: &str = "nervess-studio is a DAW. Start with describe_project for a readable summary \
(tracks, sounds, mix, which bars play, chords), get_project when you need ids, and list_devices for the instruments and effects you can use (with their parameters). Change the \
project with execute (one or more commands, applied as one undoable step). You cannot hear: after \
changes, render_and_analyze gives levels, clipping and the loudness over time, analyze_mix the \
loudness, frequency balance and level of each track and section, and spectrum the bands of one track. Every action you \
take is logged next to the human's, and the human's taste is learnt from it: get_taste gives it in a few keyed lines \
with evidence counts (explain_taste says why one holds), taste_profile in full what they keep, undo and like; suggest_from_taste gives concrete starting points (instrument, preset, settings, levels, note range) \
before you add a part or set up a device; recent_feedback shows which of your edits they undid or changed; \
log_feedback records what they tell you they like or dislike. \
The human may leave you requests in the inbox tool: do them and mark each with inbox_done. \
The prompts make_a_track and mix_check walk through whole jobs; the resources studio://guide/notation and \
studio://guide/theory list the note text syntax and every scale, progression and drum genre.";
