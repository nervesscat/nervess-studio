//! MCP tools, one module per area. Add a module, then list its tools in [`all`].

pub mod analysis;
pub mod arrange;
pub mod clips;
pub mod describe;
pub mod devices;
pub mod edit_ops;
pub mod files;
pub mod groups;
pub mod hints;
pub mod inbox;
pub mod live;
pub mod log;
pub mod master_chain;
pub mod mastering;
pub mod mixer;
pub mod music;
pub mod music_gen;
pub mod music_groove;
pub mod music_harmony;
pub mod notes;
pub mod plugins;
pub mod presets;
pub mod project;
pub mod reference;
pub mod render;
pub mod resonance;
pub mod sections;
pub mod semantic;
pub mod sysex;
pub mod taste;
pub mod tempo;
pub mod tempo_map;
pub mod tracks;
pub mod translation;
pub mod transport;

use crate::Tool;

pub fn all() -> Vec<Tool> {
    let mut v = Vec::new();
    v.extend(project::tools());
    v.extend(describe::tools());
    v.extend(tracks::tools());
    v.extend(groups::tools());
    v.extend(clips::tools());
    v.extend(sections::tools());
    v.extend(edit_ops::tools());
    v.extend(notes::tools());
    v.extend(music::tools());
    v.extend(music_gen::tools());
    v.extend(music_groove::tools());
    v.extend(music_harmony::tools());
    v.extend(arrange::tools());
    v.extend(tempo_map::tools());
    v.extend(devices::tools());
    v.extend(semantic::tools());
    v.extend(sysex::tools());
    v.extend(plugins::tools());
    v.extend(presets::tools());
    v.extend(mixer::tools());
    v.extend(render::tools());
    v.extend(files::tools());
    v.extend(transport::tools());
    v.extend(live::tools());
    v.extend(analysis::tools());
    v.extend(translation::tools());
    v.extend(master_chain::tools());
    v.extend(reference::tools());
    v.extend(resonance::tools());
    v.extend(hints::tools());
    v.extend(tempo::tools());
    v.extend(log::tools());
    v.extend(taste::tools());
    v.extend(mastering::tools());
    v.extend(inbox::tools());
    v
}
