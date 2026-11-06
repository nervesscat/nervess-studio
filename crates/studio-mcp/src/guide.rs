//! What an agent reads first: the server's instructions, sent with `initialize`.

pub const INSTRUCTIONS: &str = "nervess-studio is a DAW. Start with describe_project for a readable summary \
(tracks, sounds, mix, which bars play, chords), get_project when you need ids, and list_devices for the instruments and effects you can use (with their parameters). Change the \
project with execute (one or more commands, applied as one undoable step). You cannot hear: after \
changes, render_and_analyze gives levels, clipping and the loudness over time, analyze_mix the \
loudness, frequency balance and level of each track and section, and spectrum the bands of one track. Every action you \
take is logged next to the human's; read_actions shows what the human did, so you can follow their taste. \
The prompts make_a_track and mix_check walk through whole jobs; the resources studio://guide/notation and \
studio://guide/theory list the note text syntax and every scale, progression and drum genre. \
The project's file: project_file (path, unsaved changes), save_project (a path saves as; relative paths go in \
the projects folder, .nervess is added), open_project, new_project and list_recent_projects; opening or \
starting a project autosaves unsaved work first.";
