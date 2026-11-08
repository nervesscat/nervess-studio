//! What an agent reads first: the server's instructions, sent with `initialize`.

pub const INSTRUCTIONS: &str = "nervess-studio is a DAW. Start with describe_project for a readable summary \
(tracks, sounds, mix, which bars play, chords), get_project when you need ids, and list_devices for the instruments and effects you can use (with their parameters). Change the \
project with execute (one or more commands, applied as one undoable step). You cannot hear: after \
changes, render_and_analyze gives levels, clipping and the loudness over time, analyze_mix the \
loudness, frequency balance and level of each track and section, spectrum the bands of one track, and tempo_hint the \
tempo of a sample or loop before you use it. Lay out the song with set_sections (or arrange from a loop), shape its \
tempo with set_tempo_map, and bus tracks together with group_tracks. Every action you \
take is logged next to the human's, and the human's taste is learnt from it: get_taste gives it in a few keyed lines \
with evidence counts (explain_taste says why one holds), taste_profile in full what they keep, undo and like; suggest_from_taste gives concrete starting points (instrument, preset, settings, levels, note range) \
before you add a part or set up a device; recent_feedback shows which of your edits they undid or changed; \
log_feedback records what they tell you they like or dislike. \
Audio clips: edit_audio_clip sets gain, fades and their curves, reverse, normalize and DC removal; \
normalize_clips matches or normalizes many clips by peak, RMS or LUFS, fade_clips fades many at once, crossfade_clips makes a crossfade at an edit point; \
set_clip_gain_envelope draws clip gain over time and level_clip rides it toward a level; trim_audio_clip trims to zero crossings and slips; \
detect_transients, slice_clip, transients_to_midi and slice_to_sampler cut loops at their hits; \
strip_silence removes the silence between phrases; \
consolidate_clips and bounce_selection print audio to new files. \
The human may leave you requests in the inbox tool: do them and mark each with inbox_done. \
The prompts make_a_track and mix_check walk through whole jobs; the resources studio://guide/notation and \
studio://guide/theory list the note text syntax and every scale, progression and drum genre.";

#[cfg(test)]
mod tests {
    /// Every tool or prompt the instructions name exists, so they never point at a renamed one.
    #[test]
    fn the_instructions_name_real_tools() {
        let tools: Vec<&str> = crate::tools::all().iter().map(|t| t.name).collect();
        let prompts: Vec<String> = crate::prompts::all()
            .iter()
            .map(|p| p.name.to_string())
            .collect();
        let words = super::INSTRUCTIONS
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ':' || c == '/'))
            .filter(|w| w.contains('_') && !w.contains("://"));
        for w in words {
            assert!(
                tools.contains(&w) || prompts.iter().any(|p| p == w),
                "the instructions name {w:?}, which is no tool or prompt"
            );
        }
    }
}
