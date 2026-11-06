//! What an agent reads first: the server's instructions, sent with `initialize`.

pub const INSTRUCTIONS: &str = "nervess-studio is a DAW. Start with get_project to see tracks, clips and devices, \
and list_devices for the instruments and effects you can use (with their parameters). Change the \
project with execute (one or more commands, applied as one undoable step). You cannot hear: after \
changes, render_and_analyze gives levels, clipping and the loudness over time, analyze_mix the \
loudness, frequency balance and level of each track and section, and spectrum the bands of one track. Every action you \
take is logged next to the human's; read_actions shows what the human did, so you can follow their taste.";
