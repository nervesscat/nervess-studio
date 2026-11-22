//! `nervess`: the studio from the command line. Render a project to WAV or FLAC (with stems),
//! run a JSON list of commands against a project, list devices and presets, analyse audio,
//! convert MIDI to a project, validate a project, and serve MCP over stdio (`nervess mcp`).
//!
//! Every edit goes through `studio_core::Session` as commands, as everywhere else in the studio.
//! Machine-readable results go to stdout as JSON (or markdown with `--format md`); messages go
//! to stderr.

mod analyse;
mod call;
mod collect;
mod compare;
mod convert;
mod devices;
mod diff;
mod doctor;
mod errors;
mod export;
mod flac;
mod image;
mod info;
mod interchange;
mod log;
mod ls;
mod per_track;
mod play;
mod qc;
mod recordings;
mod recover;
mod render;
mod replay;
mod run;
mod soundbanks;
mod stems;
mod tags;
mod tempo;
mod validate;

use anyhow::{bail, Context, Result};
use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};
use serde_json::json;
use std::io::Read;
use std::path::{Path, PathBuf};
use studio_core::{Actor, Command, Project, Session, Source};

#[derive(Parser)]
#[command(
    name = "nervess",
    version,
    about = "nervess-studio from the command line"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum OutFormat {
    Json,
    #[value(alias = "markdown")]
    Md,
}

#[derive(Subcommand)]
enum Cmd {
    /// Render a project's mix (and stems) to WAV or FLAC.
    Render(RenderArgs),
    /// Export through the studio's export pipeline: WAV, FLAC, MP3, Ogg or Opus, with rate
    /// conversion, dither, loudness targets, tags, presets, stems or marker sections.
    Export(Box<export::ExportArgs>),
    /// Play a project on the default audio device (Ctrl-C stops).
    Play {
        project: PathBuf,
        /// Start, in beats.
        #[arg(long, default_value_t = 0.0)]
        from: f64,
        /// End, in beats (default: the last clip plus the tail).
        #[arg(long)]
        to: Option<f64>,
        /// Seconds after the last clip.
        #[arg(long, default_value_t = 2.0)]
        tail: f64,
        /// One section: a marker's name (or number) to the next marker.
        #[arg(long, conflicts_with_all = ["from", "to"])]
        section: Option<String>,
        /// Loop the range (the project's loop region with --loop alone) until stopped.
        #[arg(long = "loop")]
        looped: bool,
        /// Stop after this many seconds.
        #[arg(long)]
        seconds: Option<f64>,
    },
    /// Run a JSON list of commands against a project file and save it.
    Run(RunArgs),
    /// Create an empty project file.
    New {
        project: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        tempo: Option<f64>,
        /// Start from a template: a built-in genre starter (House, Hip Hop, ...) or one saved
        /// in the data folder (see `nervess templates`).
        #[arg(long)]
        template: Option<String>,
        /// The data folder user templates are saved in.
        #[arg(long)]
        data: Option<PathBuf>,
        /// Replace an existing file.
        #[arg(long)]
        force: bool,
    },
    /// The unsaved work a studio left in its data dir (after a crash, or a quit without
    /// saving): list it, save one to a project file (`--save N [-o file]`), or discard one.
    Recover {
        /// The studio's data dir (default: the platform's).
        #[arg(long)]
        data: Option<PathBuf>,
        /// Save unsaved work N (as listed) to its file, or to `-o`.
        #[arg(long, conflicts_with = "discard")]
        save: Option<usize>,
        /// Where `--save` writes (default: the file it belongs to, else <data>/projects).
        #[arg(short, long, requires = "save")]
        out: Option<PathBuf>,
        /// Delete unsaved work N.
        #[arg(long)]
        discard: Option<usize>,
        #[arg(long, value_enum, default_value = "md")]
        format: OutFormat,
    },
    /// The soundbank library: look for free and open-source banks on public sources (candidates,
    /// licences classified, nothing downloaded), list the library, see the sources.
    Soundbanks {
        #[command(subcommand)]
        cmd: soundbanks::SoundbankCmd,
    },
    /// List the project templates `nervess new --template` starts from.
    Templates {
        /// Only this genre.
        #[arg(long)]
        genre: Option<String>,
        #[arg(long)]
        data: Option<PathBuf>,
        #[arg(long, value_enum, default_value = "md")]
        format: OutFormat,
    },
    /// The WAV files in a recordings folder and which of the projects use them (as a clip or a
    /// take); `--prune` deletes the ones none of the given projects uses.
    Recordings {
        /// The recordings folder (the studio's data dir has one: `recordings/`).
        dir: PathBuf,
        /// Every project that may use them: a file only these projects ignore is "unused".
        #[arg(required = true)]
        projects: Vec<PathBuf>,
        #[arg(long)]
        prune: bool,
        #[arg(long, value_enum, default_value = "md")]
        format: OutFormat,
    },
    /// Summarise a project: tempo, length, tracks with their devices and clips.
    Info {
        project: PathBuf,
        #[arg(long, value_enum, default_value = "json")]
        format: OutFormat,
    },
    /// List the projects under a folder: tempo, length, tracks and the devices they use.
    Ls {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Only projects using this device kind or namespace (fx.hall, fx, clap:).
        #[arg(long)]
        uses: Option<String>,
        /// How many folders down to look.
        #[arg(long, default_value_t = 4)]
        depth: usize,
        #[arg(long, value_enum, default_value = "md")]
        format: OutFormat,
    },
    /// List devices (instruments and effects), optionally matching a kind or search words.
    Devices {
        query: Option<String>,
        /// instrument or effect.
        #[arg(long)]
        role: Option<String>,
        /// Include every parameter.
        #[arg(long)]
        params: bool,
        /// Only the kinds, one per line (for shell scripts).
        #[arg(long, conflicts_with = "params")]
        kinds: bool,
        #[arg(long, value_enum, default_value = "json")]
        format: OutFormat,
    },
    /// Show one factory preset: every parameter in its unit, and what it moves from the default.
    Preset {
        /// Device kind, short name or search words (synth.dx, dx, "tape echo").
        kind: String,
        /// Preset name (case-insensitive; a unique part also matches).
        name: String,
        #[arg(long, value_enum, default_value = "md")]
        format: OutFormat,
    },
    /// List factory presets, optionally of devices matching a kind or search words.
    Presets {
        query: Option<String>,
        #[arg(long)]
        role: Option<String>,
        /// Only presets with this tag, e.g. bass, pad, 80s (repeatable: all must match).
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long, value_enum, default_value = "json")]
        format: OutFormat,
    },
    /// Analyse a WAV or FLAC file (or a project, rendered first): loudness, peaks, spectrum.
    #[command(alias = "analyse")]
    /// Several files (or folders of WAV/FLAC) give one report each, and a table with --format md.
    /// With --lufs, --max-true-peak or --no-clip each file is checked; a failure exits 1.
    Analyze {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[arg(long, value_enum, default_value = "json")]
        format: OutFormat,
        /// Sample rate when rendering a project.
        #[arg(long, default_value_t = 48_000)]
        rate: u32,
        /// Check the integrated loudness against this target (LUFS).
        #[arg(long, allow_hyphen_values = true)]
        lufs: Option<f32>,
        /// How far from --lufs passes, in LU.
        #[arg(long, default_value_t = 1.0, requires = "lufs")]
        tolerance: f32,
        /// Check that the true peak is at most this (dBTP).
        #[arg(long, allow_hyphen_values = true)]
        max_true_peak: Option<f32>,
        /// Check that no sample clips.
        #[arg(long)]
        no_clip: bool,
        /// For a project: measure each marker section too (loudness against the song's).
        #[arg(long)]
        sections: bool,
        /// Add the short-term loudness once a second.
        #[arg(long)]
        envelope: bool,
        /// For a project: measure each track alone too (loudness against the mix).
        #[arg(long)]
        tracks: bool,
    },
    /// Convert an audio file between WAV and FLAC, bit depths and sample rates, or a project:
    /// .nervess and .dawproject (Bitwig, Studio One, Cubase) both ways, .flp (FL Studio),
    /// .als (Ableton Live), .rpp (REAPER), .musicxml/.mxl (a score) in, .mid or .musicxml out.
    Convert {
        input: PathBuf,
        /// The output file; its extension (.wav or .flac) sets the format.
        output: PathBuf,
        /// Resample to this rate (Hz).
        #[arg(long)]
        rate: Option<u32>,
        /// 16, 24 or 32f (default 32f for WAV, 24 for FLAC).
        #[arg(long)]
        bits: Option<String>,
        /// Gain in dB.
        #[arg(long, allow_hyphen_values = true, default_value_t = 0.0)]
        gain: f32,
        /// Normalise the peak to this level (dBFS), after the gain.
        #[arg(long, allow_hyphen_values = true)]
        normalize: Option<f32>,
        /// Fold to mono (both channels the same).
        #[arg(long)]
        mono: bool,
        /// Cut silence from both ends: below this level, -60 dBFS when given without a value.
        #[arg(long, allow_hyphen_values = true, num_args = 0..=1, default_missing_value = "-60")]
        trim: Option<f32>,
        /// Replace an existing output file.
        #[arg(long)]
        force: bool,
    },
    /// Estimate the tempo (BPM) of WAV/FLAC files, folders of them, or projects.
    Tempo {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Slowest tempo considered.
        #[arg(long, default_value_t = 70.0)]
        min: f64,
        /// Fastest tempo considered.
        #[arg(long, default_value_t = 180.0)]
        max: f64,
        #[arg(long, value_enum, default_value = "json")]
        format: OutFormat,
    },
    /// Compare two WAV/FLAC files or projects: loudness, peaks, range, width and tonal balance,
    /// B against A (a change, or a mix against a reference).
    Compare {
        a: PathBuf,
        b: PathBuf,
        #[arg(long, value_enum, default_value = "md")]
        format: OutFormat,
    },
    /// Draw a waveform (or --spectrogram) of a WAV, FLAC or project as a PNG.
    Image {
        input: PathBuf,
        /// The PNG (default: next to the input).
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// A spectrogram (log frequency) instead of the waveform.
        #[arg(long)]
        spectrogram: bool,
        #[arg(long, default_value_t = 1600)]
        width: usize,
        #[arg(long, default_value_t = 400)]
        height: usize,
    },
    /// Import stems (WAV/FLAC files or folders of them) as audio tracks of a new project.
    Stems {
        #[arg(required = true)]
        stems: Vec<PathBuf>,
        /// The project to write.
        #[arg(short, long)]
        out: PathBuf,
        /// The song's tempo, so clips are the right length in beats.
        #[arg(long, default_value_t = 120.0)]
        tempo: f64,
        /// Project name (default: the file name).
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        force: bool,
    },
    /// Convert a standard MIDI file into a project (or add it to one with --into).
    Midi(MidiArgs),
    /// Export a project's MIDI clips to a standard MIDI file.
    ExportMidi {
        project: PathBuf,
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Only these tracks (id or name; repeatable).
        #[arg(long = "track")]
        tracks: Vec<String>,
        /// One file per track: `<out> NN <track>.mid`.
        #[arg(long)]
        split: bool,
    },
    /// What changed between two project files. Exits 1 when they differ.
    Diff {
        a: PathBuf,
        b: PathBuf,
        /// Only the counts: added, removed, changed.
        #[arg(long)]
        stat: bool,
        #[arg(long, value_enum, default_value = "md")]
        format: OutFormat,
    },
    /// Copy a project and every audio file it plays into one folder (files in samples/, clips
    /// relinked), so it opens anywhere.
    Collect {
        project: PathBuf,
        /// The folder to create.
        #[arg(short, long)]
        out: PathBuf,
        /// Collect what is there and leave missing files as they were.
        #[arg(long)]
        allow_missing: bool,
        /// Write into a folder that is not empty.
        #[arg(long)]
        force: bool,
    },
    /// Rebuild a project from an action log (up to a point) and save it.
    Replay {
        log: PathBuf,
        /// The project file to write.
        #[arg(short, long)]
        out: PathBuf,
        /// Stop after the entry with this seq.
        #[arg(long)]
        until_seq: Option<u64>,
        /// Stop at this time (Unix milliseconds).
        #[arg(long)]
        until_ms: Option<u64>,
        /// Start from the log's last session_start.
        #[arg(long)]
        last_session: bool,
        /// Read the rotated logs (actions.N.jsonl) too.
        #[arg(long)]
        rotated: bool,
        #[arg(long)]
        force: bool,
    },
    /// Run one of the studio's MCP tools on a project file, without a server, and save it.
    Call {
        project: PathBuf,
        /// The tool (see `nervess tools`); omit it with --batch.
        tool: Option<String>,
        /// The tool's arguments as JSON (`-` reads stdin; default `{}`).
        arguments: Option<String>,
        /// A JSON file (or `-`) of calls: [{"tool": ..., "arguments": {...}}, ...].
        #[arg(long, conflicts_with_all = ["tool", "arguments"])]
        batch: Option<PathBuf>,
        /// Save to this file instead of the project.
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Start from an empty project when the file does not exist.
        #[arg(long)]
        new: bool,
        /// Run and report without saving.
        #[arg(long)]
        dry_run: bool,
        /// The agent name the edits are logged under (default "cli").
        #[arg(long, default_value = "cli")]
        agent: String,
        /// Where tools put renders and imported samples (default: the project's folder).
        #[arg(long)]
        data: Option<PathBuf>,
        /// Append the actions to this action log (JSON lines).
        #[arg(long)]
        log: Option<PathBuf>,
    },
    /// List the MCP tools `nervess call` (and `nervess mcp`) offer.
    Tools {
        /// Only tools whose name or description contains this.
        query: Option<String>,
        /// Only the names, one per line.
        #[arg(long)]
        names: bool,
        #[arg(long, value_enum, default_value = "json")]
        format: OutFormat,
    },
    /// Print a shell completion script (bash, zsh, fish, elvish or powershell).
    Completions { shell: clap_complete::Shell },
    /// Write the man pages (nervess.1 and one per subcommand) into a directory.
    Man {
        #[arg(default_value = ".")]
        dir: PathBuf,
    },
    /// Read an action log: entries, sessions, the taste profile.
    #[command(subcommand)]
    Log(log::LogCmd),
    /// The dev error log: errors and panics the studio raised, grouped by problem; --follow
    /// to watch new ones; --with-actions <id> to see what happened just before one.
    Errors(errors::ErrorsArgs),
    /// Check project files: devices, parameters, ids and references. Exits 1 on errors.
    Validate {
        #[arg(required = true)]
        projects: Vec<PathBuf>,
        #[arg(long, value_enum, default_value = "json")]
        format: OutFormat,
        /// Warnings fail too.
        #[arg(long)]
        strict: bool,
        /// Repair what commands can (parameters out of range, clips on missing tracks, sends
        /// to non-returns) as one undo step, save, then validate again. One project only.
        #[arg(long)]
        fix: bool,
        /// With --fix: save here instead of over the project.
        #[arg(short, long, requires = "fix")]
        out: Option<PathBuf>,
    },
    /// Run the studio server: the UI's HTTP API, live updates and MCP over HTTP (the same as
    /// `nervess-studio`).
    Serve {
        /// Port (0 picks a free one).
        #[arg(long, default_value_t = 7340)]
        port: u16,
        #[arg(long)]
        data: Option<PathBuf>,
        #[arg(long)]
        project: Option<PathBuf>,
        /// The built UI's folder.
        #[arg(long)]
        ui: Option<PathBuf>,
        #[arg(long)]
        no_audio: bool,
    },
    /// What this install sees: data folder, audio output, plugin folders, UI, devices.
    Doctor {
        #[arg(long)]
        data: Option<PathBuf>,
        /// Skip opening the audio device.
        #[arg(long)]
        no_audio: bool,
        #[arg(long, value_enum, default_value = "md")]
        format: OutFormat,
    },
    /// Print how to register `nervess mcp` with an MCP client (this binary's full path).
    McpConfig {
        /// json: an `mcpServers` entry for a client's config file; claude: a `claude mcp add`
        /// command line.
        #[arg(long, value_parser = ["json", "claude"], default_value = "json")]
        r#for: String,
        /// The server's name in the client.
        #[arg(long, default_value = "nervess-studio")]
        name: String,
        /// Pass `--no-audio` to the server.
        #[arg(long)]
        no_audio: bool,
        /// Pass `--data <dir>` to the server.
        #[arg(long)]
        data: Option<PathBuf>,
        /// Register it now with Claude Code: runs `claude mcp add --scope user`, so every
        /// project sees the studio. Needs the `claude` CLI on PATH; without it, the command
        /// is printed to run where it is.
        #[arg(long, conflicts_with = "for")]
        install: bool,
    },
    /// Serve MCP over stdin/stdout (the same as `nervess-studio --stdio`).
    Mcp {
        /// Data dir for the action log, autosaves and samples.
        #[arg(long)]
        data: Option<PathBuf>,
        /// Project to open.
        #[arg(long)]
        project: Option<PathBuf>,
        /// Play on a silent clock instead of the audio device.
        #[arg(long)]
        no_audio: bool,
    },
}

#[derive(Args)]
struct RenderArgs {
    /// One or more project files.
    #[arg(required = true)]
    projects: Vec<PathBuf>,
    /// Output file (default: next to the project, `<project>.wav`). One project only.
    #[arg(short, long, conflicts_with = "out_dir")]
    out: Option<PathBuf>,
    /// Write `<project>.<ext>` for each project into this folder.
    #[arg(long)]
    out_dir: Option<PathBuf>,
    /// Render again whenever a project file changes (one JSON line per render; Ctrl-C stops).
    #[arg(long)]
    watch: bool,
    /// With --watch: stop after this many renders (for scripts and tests).
    #[arg(long, hide = true, requires = "watch")]
    watch_count: Option<usize>,
    /// wav or flac (default: from the output's extension).
    #[arg(long)]
    format: Option<String>,
    /// 16, 24 or 32f (default 32f for WAV, 24 for FLAC).
    #[arg(long)]
    bits: Option<String>,
    #[arg(long, default_value_t = 48_000)]
    rate: u32,
    /// Start, in beats.
    #[arg(long, default_value_t = 0.0)]
    from: f64,
    /// End, in beats (default: the end of the last clip plus the tail).
    #[arg(long)]
    to: Option<f64>,
    /// Release tail after the last clip, in seconds.
    #[arg(long, default_value_t = 2.0)]
    tail: f64,
    /// Also write one file per track, into `<out> stems/`.
    #[arg(long)]
    stems: bool,
    /// Only the stems, no mix.
    #[arg(long, requires = "stems")]
    no_mix: bool,
    /// Stem only these tracks (id or name; repeatable).
    #[arg(long = "track")]
    tracks: Vec<String>,
    /// Bypass the master chain on the stems.
    #[arg(long)]
    stems_dry_master: bool,
    /// Normalise each file's peak to this level (dBFS).
    #[arg(long, allow_hyphen_values = true, conflicts_with = "lufs")]
    normalize: Option<f32>,
    /// Gain the mix to this integrated loudness, e.g. -14 (stems get the same gain).
    #[arg(long, allow_hyphen_values = true)]
    lufs: Option<f32>,
    /// With --lufs: the highest true peak allowed, in dBTP.
    #[arg(long, allow_hyphen_values = true, default_value_t = -1.0)]
    ceiling: f32,
    /// Render one section: a marker's name (or its number, from 1) to the next marker.
    #[arg(long, conflicts_with_all = ["from", "to", "loop_region"])]
    section: Option<String>,
    /// Render the loop region.
    #[arg(long = "loop", conflicts_with_all = ["from", "to"])]
    loop_region: bool,
    /// Title tag (default: the project's name).
    #[arg(long)]
    title: Option<String>,
    /// Artist tag (default: the project info's artist).
    #[arg(long)]
    artist: Option<String>,
    /// Album tag.
    #[arg(long)]
    album: Option<String>,
    /// Comment tag.
    #[arg(long)]
    comment: Option<String>,
    /// Write no metadata (title, artist, BPM, software) into the files.
    #[arg(long, conflicts_with_all = ["title", "artist", "album", "comment"])]
    no_tags: bool,
    /// One file per marker section: `<out> NN <section>.<ext>` (with --lufs, all at the whole
    /// song's gain).
    #[arg(long, conflicts_with_all = ["from", "to", "section", "loop_region"])]
    split_sections: bool,
}

#[derive(Args)]
struct RunArgs {
    project: PathBuf,
    /// The commands: a JSON file, or `-` for stdin.
    commands: PathBuf,
    /// Save to this file instead of the project.
    #[arg(short, long)]
    out: Option<PathBuf>,
    /// Start from an empty project when the file does not exist.
    #[arg(long)]
    new: bool,
    /// Check the commands and report, without saving.
    #[arg(long)]
    dry_run: bool,
    /// The agent name the commands are logged under (default: the human).
    #[arg(long)]
    agent: Option<String>,
    /// Append the actions to this action log (JSON lines).
    #[arg(long)]
    log: Option<PathBuf>,
    /// Run each command as its own undo step and go on past failures (each one's result is
    /// reported; exits 1 if any failed). Default: all or nothing, one undo step.
    #[arg(long)]
    keep_going: bool,
}

#[derive(Args)]
struct MidiArgs {
    midi: PathBuf,
    /// Only show what the file holds (tracks, notes, ranges, tempo, length); write nothing.
    #[arg(long, conflicts_with_all = ["out", "into", "force"])]
    info: bool,
    /// The project to write (default: next to the MIDI file, `<name>.nervess`).
    #[arg(short, long)]
    out: Option<PathBuf>,
    /// Add to this project instead of a new one (saved to --out, or back to it).
    #[arg(long)]
    into: Option<PathBuf>,
    /// Instrument for the tracks (default synth.poly).
    #[arg(long)]
    instrument: Option<String>,
    /// Instrument for General MIDI drum tracks (default synth.drums).
    #[arg(long)]
    drums: Option<String>,
    /// Where the clips start, in beats.
    #[arg(long, default_value_t = 0.0)]
    at: f64,
    /// Replace an existing output file.
    #[arg(long)]
    force: bool,
}

fn main() {
    // Plugin scans run this executable again with `--scan-plugin` (from `nervess mcp`).
    studio_host::scanner::serve_scans();
    // `soundbank:` paths in a project resolve through the studio's library (renders, replays).
    studio_soundbank::Library::open(&studio_soundbank::default_data_dir()).install_resolver();
    let cli = Cli::parse();
    match dispatch(cli.cmd) {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("nervess: {e:#}");
            std::process::exit(1);
        }
    }
}

/// A word for a shell command line: quoted when it has a space or a quote.
fn shell_quote(s: &str) -> String {
    if s.contains([' ', '"', '\'']) {
        format!("'{}'", s.replace('\'', "'\\''"))
    } else {
        s.to_string()
    }
}

/// Runs `claude mcp add --scope user <name> -- <exe> <args>` with Claude Code's own CLI, so
/// the registration is the one `claude` would write. Without the CLI, the line to run is the
/// error, so nothing is half-done.
fn install_claude(name: &str, exe: &str, args: &[String]) -> anyhow::Result<i32> {
    let mut words: Vec<&str> = vec!["mcp", "add", "--scope", "user", name, "--", exe];
    words.extend(args.iter().map(String::as_str));
    let line = std::iter::once("claude".to_string())
        .chain(words.iter().map(|w| shell_quote(w)))
        .collect::<Vec<_>>()
        .join(" ");
    match std::process::Command::new("claude").args(&words).status() {
        Ok(status) if status.success() => {
            println!("Registered `{name}` with Claude Code for every project (user scope).");
            Ok(0)
        }
        Ok(status) => {
            anyhow::bail!("`{line}` failed ({status}); if `{name}` is registered already, remove it with `claude mcp remove {name}` and try again")
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            anyhow::bail!("the claude CLI is not on PATH; run this where it is: {line}")
        }
        Err(e) => anyhow::bail!("could not run claude: {e}"),
    }
}

pub(crate) fn print_json(v: &serde_json::Value) {
    out(&format!(
        "{}\n",
        serde_json::to_string_pretty(v).unwrap_or_default()
    ));
}

/// Writes a result to stdout. A closed pipe (`nervess devices | head`) ends the program
/// quietly, as for any Unix tool, instead of a panic.
pub(crate) fn out(s: &str) {
    use std::io::Write;
    let mut o = std::io::stdout().lock();
    if let Err(e) = o.write_all(s.as_bytes()).and_then(|()| o.flush()) {
        if e.kind() == std::io::ErrorKind::BrokenPipe {
            std::process::exit(0);
        }
        eprintln!("nervess: writing the result: {e}");
        std::process::exit(1);
    }
}

fn open(path: &Path) -> Result<Project> {
    Ok(studio_files::project::open(path)?)
}

/// The project `--new` starts from: empty, named after its file (as `nervess new` names it).
fn new_project(path: &Path) -> Project {
    let mut p = Project::default();
    if let Some(stem) = path.file_stem() {
        let name = stem.to_string_lossy().into_owned();
        let _ = studio_core::apply(&mut p, &Command::SetProjectName { name });
    }
    p
}

fn base_dir(path: &Path) -> Option<PathBuf> {
    path.parent().map(|d| {
        if d.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            d.to_path_buf()
        }
    })
}

fn is_project(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(studio_files::project::EXTENSION) || e == "json")
}

/// The files to analyse: folders are expanded to their WAV and FLAC files, sorted.
fn expand_audio(paths: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for p in paths {
        if p.is_dir() {
            let mut found: Vec<PathBuf> = std::fs::read_dir(p)
                .with_context(|| format!("reading {}", p.display()))?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|f| {
                    f.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "wav" | "flac"))
                })
                .collect();
            if found.is_empty() {
                bail!("{}: no WAV or FLAC files", p.display());
            }
            found.sort();
            out.extend(found);
        } else {
            out.push(p.clone());
        }
    }
    Ok(out)
}

fn dispatch(cmd: Cmd) -> Result<i32> {
    match cmd {
        Cmd::Render(a) => return cmd_render(&a),
        Cmd::Export(a) => return export::run(&a),
        Cmd::Run(a) => return cmd_run(a),
        Cmd::Log(c) => log::run(c)?,
        Cmd::Errors(a) => return errors::run(a),
        Cmd::Play {
            project,
            from,
            to,
            tail,
            section,
            looped,
            seconds,
        } => {
            let p = open(&project)?;
            let only_loop = looped && section.is_none() && to.is_none() && from == 0.0;
            let (from, to) = match render::range_of(&p, section.as_deref(), only_loop)? {
                Some((f, t)) => (f, Some(t)),
                None => (from, to),
            };
            let range = play::Range {
                from,
                to,
                tail_seconds: tail,
                looped,
                max_seconds: seconds,
            };
            play::play(&p, base_dir(&project).as_deref(), &range)?;
        }
        Cmd::New {
            project,
            name,
            tempo,
            template,
            data,
            force,
        } => {
            let path = studio_files::project::with_extension(&project);
            if path.exists() && !force {
                bail!("{} exists (--force to replace it)", path.display());
            }
            let mut session = Session::new(Project::default());
            if let Some(t) = &template {
                let data = data.unwrap_or_else(studio_server::default_data_dir);
                let mut host = call::CliHost { file: None };
                let calls = [call::Call {
                    tool: "new_from_template".into(),
                    arguments: json!({ "template": t }),
                }];
                call::run(&mut session, Actor::human(), &data, &mut host, &calls)?;
            }
            let name = name.unwrap_or_else(|| {
                path.file_stem()
                    .map_or("Untitled".into(), |s| s.to_string_lossy().into_owned())
            });
            let mut cmds = vec![Command::SetProjectName { name }];
            if let Some(bpm) = tempo {
                cmds.push(Command::SetTempo { bpm });
            }
            session
                .execute_batch(&Actor::human(), Source::Script, cmds)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            let saved = studio_files::project::save(&path, session.project())?;
            print_json(&json!({ "saved": saved }));
        }
        Cmd::Recover {
            data,
            save,
            out,
            discard,
            format,
        } => {
            let data = data.unwrap_or_else(studio_server::default_data_dir);
            if let Some(n) = save {
                print_json(&recover::save(&data, n, out)?);
            } else if let Some(n) = discard {
                print_json(&recover::discard(&data, n)?);
            } else {
                let v = recover::list(&data);
                match format {
                    OutFormat::Json => print_json(&v),
                    OutFormat::Md => print!("{}", recover::markdown(&v)),
                }
            }
        }
        Cmd::Soundbanks { cmd } => return soundbanks::run(cmd),
        Cmd::Templates {
            genre,
            data,
            format,
        } => {
            let data = data.unwrap_or_else(studio_server::default_data_dir);
            let mut session = Session::new(Project::default());
            let mut host = call::CliHost { file: None };
            let mut args = json!({});
            if let Some(g) = genre {
                args["genre"] = json!(g);
            }
            let calls = [call::Call {
                tool: "list_templates".into(),
                arguments: args,
            }];
            let r = call::run(&mut session, Actor::human(), &data, &mut host, &calls)?
                .pop()
                .unwrap_or_default();
            match format {
                OutFormat::Json => print_json(&r),
                OutFormat::Md => {
                    let mut s = String::from(
                        "| Template | Genre | BPM | Tracks | Description |\n|---|---|---|---|---|\n",
                    );
                    for t in r["templates"].as_array().into_iter().flatten() {
                        let tracks: Vec<&str> = t["tracks"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|x| x.as_str())
                            .collect();
                        s.push_str(&format!(
                            "| {}{} | {} | {} | {} | {} |\n",
                            t["name"].as_str().unwrap_or(""),
                            if t["builtin"] == false {
                                " (yours)"
                            } else {
                                ""
                            },
                            t["genre"].as_str().unwrap_or(""),
                            t["tempo_bpm"],
                            tracks.join(", "),
                            t["description"].as_str().unwrap_or("")
                        ));
                    }
                    print!("{s}");
                }
            }
        }
        Cmd::Recordings {
            dir,
            projects,
            prune,
            format,
        } => {
            let mut used = Vec::new();
            for path in &projects {
                let p = open(path)?;
                let base = path.parent().map(Path::to_path_buf).unwrap_or_default();
                used.push((
                    path.display().to_string(),
                    recordings::used_sources(&p, &base),
                ));
            }
            let rows = recordings::scan(&dir, &used)?;
            if prune {
                recordings::prune(&rows)?;
            }
            match format {
                OutFormat::Json => print_json(&json!({ "files": rows, "pruned": prune })),
                OutFormat::Md => out(&recordings::markdown(&rows, prune)),
            }
        }
        Cmd::Info { project, format } => {
            let p = open(&project)?;
            let v = info_json(&p);
            match format {
                OutFormat::Json => print_json(&v),
                OutFormat::Md => out(&info_markdown(&p)),
            }
        }
        Cmd::Ls {
            dir,
            uses,
            depth,
            format,
        } => {
            let mut rows = Vec::new();
            let mut skipped = Vec::new();
            for path in ls::find(&dir, depth) {
                match open(&path) {
                    Ok(p) => {
                        let e = ls::entry(&path, &p);
                        if uses.as_deref().is_none_or(|u| ls::uses(&e, u)) {
                            rows.push(e);
                        }
                    }
                    Err(e) => skipped.push((path, e.to_string())),
                }
            }
            match format {
                OutFormat::Json => print_json(&json!({
                    "projects": rows,
                    "unreadable": skipped.iter().map(|(p, e)| json!({"path": p, "error": e})).collect::<Vec<_>>(),
                })),
                OutFormat::Md => print!("{}", ls::markdown(&rows, &skipped)),
            }
        }
        Cmd::Devices {
            query,
            role,
            params,
            kinds,
            format,
        } => {
            let infos = devices::select(devices::parse_role(role.as_deref())?, query.as_deref())?;
            if kinds {
                for i in &infos {
                    println!("{}", i.kind);
                }
                return Ok(0);
            }
            match format {
                OutFormat::Json => print_json(&devices::devices_json(&infos, params)),
                OutFormat::Md => out(&devices::devices_markdown(&infos, params)),
            }
        }
        Cmd::Preset { kind, name, format } => {
            let (v, md) = devices::preset_show(&kind, &name)?;
            match format {
                OutFormat::Json => print_json(&v),
                OutFormat::Md => print!("{md}"),
            }
        }
        Cmd::Presets {
            query,
            role,
            tags,
            format,
        } => {
            let infos = devices::select(devices::parse_role(role.as_deref())?, query.as_deref())?;
            match format {
                OutFormat::Json => print_json(&devices::presets_json(&infos, &tags)),
                OutFormat::Md => out(&devices::presets_markdown(&infos, &tags)),
            }
        }
        Cmd::Analyze {
            files,
            format,
            rate,
            lufs,
            tolerance,
            max_true_peak,
            no_clip,
            sections,
            envelope,
            tracks,
        } => {
            let spec = qc::Spec {
                lufs,
                tolerance,
                max_true_peak,
                no_clip,
            };
            let files = expand_audio(&files)?;
            let mut rows = Vec::new();
            let mut extras = Vec::new();
            let mut per_tracks = Vec::new();
            for file in &files {
                let mut section_list = Vec::new();
                let audio = if is_project(file) {
                    let p = open(file)?;
                    if p.length_beats() <= 0.0 {
                        bail!("{}: the project has no clips", file.display());
                    }
                    if sections {
                        section_list = render::sections(&p)
                            .into_iter()
                            .map(|(n, a, b)| {
                                let (sa, sb) = (p.beats_to_seconds(a), p.beats_to_seconds(b));
                                (n, a, b, sa, sb)
                            })
                            .collect();
                        if section_list.is_empty() {
                            bail!("{}: no sections (add markers)", file.display());
                        }
                    }
                    let seconds = p.beats_to_seconds(p.length_beats()) + 2.0;
                    let audio =
                        render::render_audio(&p, base_dir(file).as_deref(), rate, 0.0, seconds);
                    if tracks {
                        let mix = studio_engine::analysis::loudness_lufs(&audio);
                        per_tracks.push(Some(per_track::measure(
                            &p,
                            base_dir(file).as_deref(),
                            rate,
                            seconds,
                            mix,
                        )));
                    } else {
                        per_tracks.push(None);
                    }
                    audio
                } else {
                    per_tracks.push(None);
                    if tracks {
                        bail!("--tracks needs a project file: {} is audio", file.display());
                    }
                    if sections {
                        bail!(
                            "--sections needs a project file: {} is audio",
                            file.display()
                        );
                    }
                    analyse::read_audio(file)?
                };
                let r = analyse::analyse(&file.display().to_string(), &audio)?;
                let secs = (!section_list.is_empty())
                    .then(|| analyse::sections(&audio, r.loudness_lufs, &section_list));
                let env = envelope.then(|| analyse::short_term_envelope(&audio));
                extras.push((secs, env));
                let checks = qc::check(&r, &spec);
                rows.push((r, checks));
            }
            let failed = rows.iter().any(|(_, c)| c.iter().any(|c| !c.pass));
            match format {
                OutFormat::Json => {
                    let mut out: Vec<serde_json::Value> = Vec::new();
                    for (((r, checks), (secs, env)), per) in
                        rows.iter().zip(&extras).zip(&per_tracks)
                    {
                        let mut v = serde_json::to_value(r)?;
                        if let Some(per) = per {
                            v["tracks"] = serde_json::to_value(per)?;
                        }
                        if let Some(secs) = secs {
                            v["sections"] = serde_json::to_value(secs)?;
                        }
                        if let Some(env) = env {
                            v["short_term_envelope_lufs"] = serde_json::to_value(env)?;
                        }
                        if !spec.is_empty() {
                            v["checks"] = serde_json::to_value(checks)?;
                            v["pass"] = json!(checks.iter().all(|c| c.pass));
                        }
                        out.push(v);
                    }
                    if out.len() == 1 {
                        print_json(&out.pop().unwrap());
                    } else {
                        print_json(&serde_json::Value::Array(out));
                    }
                }
                OutFormat::Md if rows.len() == 1 && spec.is_empty() => {
                    out(&analyse::markdown(&rows[0].0));
                    if let Some(secs) = &extras[0].0 {
                        out(&analyse::sections_markdown(secs));
                    }
                    if let Some(per) = &per_tracks[0] {
                        print!("{}", per_track::markdown(per));
                    }
                    if let Some(env) = &extras[0].1 {
                        let line: Vec<String> = env
                            .iter()
                            .map(|v| v.map_or("-".into(), |v| v.to_string()))
                            .collect();
                        out(&format!(
                            "\nShort-term loudness per second: {}\n",
                            line.join(" ")
                        ));
                    }
                }
                OutFormat::Md => out(&qc::table(&rows)),
            }
            return Ok(failed as i32);
        }
        Cmd::Midi(a) => return cmd_midi(a),
        Cmd::Stems {
            stems: inputs,
            out,
            tempo,
            name,
            force,
        } => {
            let out = studio_files::project::with_extension(&out);
            if out.exists() && !force {
                bail!("{} exists (--force to replace it)", out.display());
            }
            let files = expand_audio(&inputs)?;
            let name = name.unwrap_or_else(|| {
                out.file_stem()
                    .map_or("Stems".into(), |s| s.to_string_lossy().into_owned())
            });
            let (project, imported) = stems::import(&files, &out, &name, tempo)?;
            let saved = studio_files::project::save(&out, &project)?;
            print_json(&json!({ "saved": saved, "tracks": imported }));
        }
        Cmd::Tempo {
            files,
            min,
            max,
            format,
        } => {
            if !(20.0..=999.0).contains(&min) || max <= min || max > 999.0 {
                bail!("--min and --max must be 20 to 999 BPM, min below max");
            }
            let mut rows = Vec::new();
            for file in expand_audio(&files)? {
                let audio = if is_project(&file) {
                    let p = open(&file)?;
                    if p.length_beats() <= 0.0 {
                        bail!("{}: the project has no clips", file.display());
                    }
                    let seconds = p.beats_to_seconds(p.length_beats());
                    render::render_audio(&p, base_dir(&file).as_deref(), 48_000, 0.0, seconds)
                } else {
                    analyse::read_audio(&file)?
                };
                rows.push(tempo::detect(&file.display().to_string(), &audio, min, max));
            }
            match format {
                OutFormat::Json if rows.len() == 1 => print_json(&serde_json::to_value(&rows[0])?),
                OutFormat::Json => print_json(&serde_json::to_value(&rows)?),
                OutFormat::Md => print!("{}", tempo::markdown(&rows)),
            }
        }
        Cmd::Compare { a, b, format } => {
            let load = |f: &PathBuf| -> Result<analyse::Report> {
                let audio = if is_project(f) {
                    let p = open(f)?;
                    if p.length_beats() <= 0.0 {
                        bail!("{}: the project has no clips", f.display());
                    }
                    let seconds = p.beats_to_seconds(p.length_beats()) + 2.0;
                    render::render_audio(&p, base_dir(f).as_deref(), 48_000, 0.0, seconds)
                } else {
                    analyse::read_audio(f)?
                };
                analyse::analyse(&f.display().to_string(), &audio)
            };
            let v = compare::compare(&load(&a)?, &load(&b)?);
            match format {
                OutFormat::Json => print_json(&v),
                OutFormat::Md => print!("{}", compare::markdown(&v)),
            }
        }
        Cmd::Image {
            input,
            out,
            spectrogram,
            width,
            height,
        } => {
            let audio = if is_project(&input) {
                let p = open(&input)?;
                if p.length_beats() <= 0.0 {
                    bail!("{}: the project has no clips", input.display());
                }
                let seconds = p.beats_to_seconds(p.length_beats()) + 2.0;
                render::render_audio(&p, base_dir(&input).as_deref(), 48_000, 0.0, seconds)
            } else {
                analyse::read_audio(&input)?
            };
            let out = out.unwrap_or_else(|| {
                let stem = input
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "audio".into());
                let suffix = if spectrogram {
                    " spectrogram"
                } else {
                    " waveform"
                };
                input.with_file_name(format!("{stem}{suffix}.png"))
            });
            image::render(&audio, &out, spectrogram, width, height)?;
            print_json(&json!({ "saved": out, "width": width, "height": height }));
        }
        Cmd::Convert {
            input,
            output,
            rate,
            bits,
            gain,
            normalize,
            mono,
            trim,
            force,
        } => {
            if interchange::handles(&input, &output) {
                print_json(&interchange::convert(&input, &output, force)?);
                return Ok(0);
            }
            if output.exists() && !force {
                bail!("{} exists (--force to replace it)", output.display());
            }
            let opts = convert::Options {
                rate,
                bits,
                gain_db: gain,
                normalize_db: normalize,
                mono,
                trim_db: trim,
            };
            let file = convert::convert(&input, &output, &opts)?;
            print_json(&serde_json::to_value(&file)?);
        }
        Cmd::ExportMidi {
            project,
            out,
            tracks,
            split,
        } => {
            let p = open(&project)?;
            let out = out.unwrap_or_else(|| project.with_extension("mid"));
            // The tracks with notes to export: those named, else every one that has MIDI clips.
            let chosen: Vec<&studio_core::Track> = if tracks.is_empty() {
                p.tracks
                    .iter()
                    .filter(|t| {
                        p.clips.iter().any(|c| {
                            c.track == t.id
                                && matches!(c.content, studio_core::ClipContent::Midi { .. })
                        })
                    })
                    .collect()
            } else {
                tracks
                    .iter()
                    .map(|w| {
                        p.tracks
                            .iter()
                            .find(|t| {
                                w.parse::<studio_core::Id>().ok() == Some(t.id)
                                    || t.name.eq_ignore_ascii_case(w)
                            })
                            .with_context(|| format!("no track {w:?}"))
                    })
                    .collect::<Result<_>>()?
            };
            if chosen.is_empty() {
                bail!("no MIDI to export");
            }
            if split {
                let stem = out
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "midi".into());
                let dir = out.parent().unwrap_or(Path::new("."));
                let mut saved = Vec::new();
                for (i, t) in chosen.iter().enumerate() {
                    let file = dir.join(format!(
                        "{stem} {:02} {}.mid",
                        i + 1,
                        studio_files::project::file_stem(&t.name)
                    ));
                    studio_files::midi::export_file(&p, Some(&[t.id]), &file)?;
                    saved.push(json!({ "track": t.id, "name": t.name, "saved": file }));
                }
                print_json(&json!({ "files": saved }));
            } else {
                let ids: Vec<studio_core::Id> = chosen.iter().map(|t| t.id).collect();
                let only = (!tracks.is_empty()).then_some(ids.as_slice());
                studio_files::midi::export_file(&p, only, &out)?;
                print_json(&json!({ "saved": out, "tracks": ids }));
            }
        }
        Cmd::Diff { a, b, stat, format } => {
            let changes = diff::diff(&open(&a)?, &open(&b)?);
            let count = |op: &str| changes.iter().filter(|c| c.op == op).count();
            match format {
                _ if stat => {
                    let (add, rem, chg) = (count("added"), count("removed"), count("changed"));
                    if format == OutFormat::Json {
                        print_json(&json!({ "added": add, "removed": rem, "changed": chg }));
                    } else {
                        println!("{add} added, {rem} removed, {chg} changed");
                    }
                }
                OutFormat::Json => print_json(&serde_json::to_value(&changes)?),
                OutFormat::Md => out(&diff::markdown(&changes)),
            }
            return Ok(!changes.is_empty() as i32);
        }
        Cmd::Collect {
            project,
            out,
            allow_missing,
            force,
        } => {
            let not_empty = std::fs::read_dir(&out).is_ok_and(|mut d| d.next().is_some());
            if not_empty && !force {
                bail!("{} is not empty (--force to write into it)", out.display());
            }
            let p = open(&project)?;
            let done = collect::collect(&p, &project, &out, allow_missing)?;
            print_json(&serde_json::to_value(&done)?);
        }
        Cmd::Replay {
            log,
            out,
            until_seq,
            until_ms,
            last_session,
            rotated,
            force,
        } => {
            let out = studio_files::project::with_extension(&out);
            if out.exists() && !force {
                bail!("{} exists (--force to replace it)", out.display());
            }
            let entries = replay::read(&log, rotated)?;
            let until = replay::Until {
                seq: until_seq,
                ms: until_ms,
                last_session,
            };
            let (r, summary) = replay::replay(&entries, &until);
            let saved = studio_files::project::save(&out, r.project())?;
            print_json(&json!({ "saved": saved, "replay": summary }));
        }
        Cmd::Call {
            project,
            tool,
            arguments,
            batch,
            out,
            new,
            dry_run,
            agent,
            data,
            log,
        } => {
            let read = |src: &str| -> Result<String> {
                if src == "-" {
                    let mut s = String::new();
                    std::io::stdin().read_to_string(&mut s)?;
                    Ok(s)
                } else {
                    Ok(std::fs::read_to_string(src).with_context(|| format!("reading {src}"))?)
                }
            };
            let calls = match (batch, tool) {
                (Some(b), _) => call::parse_batch(&read(&b.to_string_lossy())?)?,
                (None, Some(tool)) => {
                    let args = match arguments.as_deref() {
                        None => json!({}),
                        Some("-") => serde_json::from_str(&read("-")?)?,
                        Some(text) => serde_json::from_str(text)
                            .context("the arguments are not JSON (quote them, or pass `-`)")?,
                    };
                    vec![call::Call {
                        tool,
                        arguments: args,
                    }]
                }
                (None, None) => bail!("name a tool, or give --batch"),
            };
            let path = studio_files::project::with_extension(&project);
            let p = if !path.exists() && new {
                new_project(&path)
            } else {
                open(&path)?
            };
            let mut session = Session::new(p);
            if let Some(log) = &log {
                session = session.with_sink(Box::new(studio_log::ActionLog::open(log)?));
            }
            let data = data
                .or_else(|| base_dir(&path))
                .unwrap_or_else(|| PathBuf::from("."));
            let mut host = call::CliHost {
                file: Some(path.clone()),
            };
            let before = session.revision();
            let results = call::run(&mut session, Actor::agent(agent), &data, &mut host, &calls)?;
            let changed = session.revision() != before;
            let saved = if changed && !dry_run {
                let out = out.unwrap_or(path);
                Some(studio_files::project::save(&out, session.project())?)
            } else {
                None
            };
            let result = if results.len() == 1 {
                results.into_iter().next().unwrap()
            } else {
                serde_json::Value::Array(results)
            };
            print_json(&json!({ "saved": saved, "changed": changed, "result": result }));
        }
        Cmd::Tools {
            query,
            names,
            format,
        } => match format {
            _ if names => {
                for t in call::tools_json(query.as_deref())
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    println!("{}", t["name"].as_str().unwrap_or(""));
                }
            }
            OutFormat::Json => print_json(&call::tools_json(query.as_deref())),
            OutFormat::Md => out(&call::tools_markdown(query.as_deref())),
        },
        Cmd::Completions { shell } => {
            clap_complete::generate(
                shell,
                &mut Cli::command(),
                "nervess",
                &mut std::io::stdout(),
            );
        }
        Cmd::Man { dir } => {
            std::fs::create_dir_all(&dir)?;
            clap_mangen::generate_to(Cli::command(), &dir)?;
            let mut pages: Vec<String> = std::fs::read_dir(&dir)?
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with("nervess") && n.ends_with(".1"))
                .collect();
            pages.sort();
            print_json(&json!({ "dir": dir, "pages": pages }));
        }
        Cmd::Validate {
            projects,
            format,
            strict,
            fix,
            out: fix_out,
        } => {
            if fix {
                if projects.len() != 1 {
                    bail!("--fix takes one project");
                }
                let path = &projects[0];
                let p = open(path)?;
                let fixes = validate::fixes(&p);
                let mut session = Session::new(p);
                let what: Vec<String> = fixes.iter().map(|(_, w)| w.clone()).collect();
                if !fixes.is_empty() {
                    session
                        .execute_batch(
                            &Actor::human(),
                            Source::Script,
                            fixes.into_iter().map(|(c, _)| c).collect(),
                        )
                        .map_err(|e| anyhow::anyhow!("{e}"))?;
                }
                let saved = if what.is_empty() {
                    None
                } else {
                    Some(studio_files::project::save(
                        fix_out.as_ref().unwrap_or(path),
                        session.project(),
                    )?)
                };
                let v = validate::validate(session.project(), base_dir(path).as_deref());
                let failed = !v.ok || (strict && v.warnings > 0);
                match format {
                    OutFormat::Json => print_json(&json!({
                        "file": path, "fixed": what, "saved": saved, "validation": v,
                    })),
                    OutFormat::Md => {
                        for w in &what {
                            println!("fixed: {w}");
                        }
                        print!("{}", validate::markdown(&path.display().to_string(), &v));
                    }
                }
                return Ok(failed as i32);
            }
            let mut failed = false;
            let mut all = Vec::new();
            for path in &projects {
                let name = path.display().to_string();
                let report = match open(path) {
                    Ok(p) => {
                        let v = validate::validate(&p, base_dir(path).as_deref());
                        failed |= !v.ok || (strict && v.warnings > 0);
                        if format == OutFormat::Md {
                            out(&validate::markdown(&name, &v));
                        }
                        json!({ "file": name, "validation": v })
                    }
                    Err(e) => {
                        failed = true;
                        if format == OutFormat::Md {
                            out(&format!("{name}: INVALID\n- error: {e}\n"));
                        }
                        json!({ "file": name, "validation": { "ok": false, "errors": 1,
                            "problems": [{ "severity": "error", "at": "file", "message": e.to_string() }] } })
                    }
                };
                all.push(report);
            }
            if format == OutFormat::Json {
                if all.len() == 1 {
                    print_json(&all.pop().unwrap());
                } else {
                    print_json(&serde_json::Value::Array(all));
                }
            }
            return Ok(failed as i32);
        }
        Cmd::Serve {
            port,
            data,
            project,
            ui,
            no_audio,
        } => {
            let mut opts = studio_server::Options {
                port,
                project,
                ui,
                ..Default::default()
            };
            if let Some(d) = data {
                opts.data = d;
            }
            if no_audio {
                opts.audio = studio_server::transport::AudioMode::Silent;
            }
            // The server logs (where it listens, warnings) through tracing, as the studio
            // binary does: to stderr and the rotating file in the data folder.
            let _log = studio_server::logging::init(&opts.log_level, Some(&opts.log_dir()));
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?
                .block_on(studio_server::run(
                    &opts,
                    |_| {},
                    studio_server::shutdown_signal(),
                ))?;
        }
        Cmd::Doctor {
            data,
            no_audio,
            format,
        } => {
            let data = data.unwrap_or_else(studio_server::default_data_dir);
            let r = doctor::report(&data, !no_audio);
            match format {
                OutFormat::Json => print_json(&r),
                OutFormat::Md => print!("{}", doctor::markdown(&r)),
            }
        }
        Cmd::McpConfig {
            r#for,
            name,
            no_audio,
            data,
            install,
        } => {
            let exe = std::env::current_exe()
                .ok()
                .and_then(|p| std::fs::canonicalize(p).ok())
                .map(studio_files::paths::plain)
                .map_or_else(|| "nervess".to_string(), |p| p.display().to_string());
            let mut args = vec!["mcp".to_string()];
            if no_audio {
                args.push("--no-audio".into());
            }
            if let Some(d) = data {
                args.push("--data".into());
                args.push(std::path::absolute(&d).unwrap_or(d).display().to_string());
            }
            if install {
                return install_claude(&name, &exe, &args);
            }
            if r#for == "claude" {
                let rest: Vec<String> = args.iter().map(|a| shell_quote(a)).collect();
                println!(
                    "claude mcp add {} -- {} {}",
                    shell_quote(&name),
                    shell_quote(&exe),
                    rest.join(" ")
                );
            } else {
                print_json(&json!({ "mcpServers": { name: { "command": exe, "args": args } } }));
            }
        }
        Cmd::Mcp {
            data,
            project,
            no_audio,
        } => {
            let mut opts = studio_server::Options {
                stdio: true,
                project,
                ..Default::default()
            };
            if let Some(d) = data {
                opts.data = d;
            }
            if no_audio {
                opts.audio = studio_server::transport::AudioMode::Silent;
            }
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?
                .block_on(studio_server::run_stdio(&opts))?;
        }
    }
    Ok(0)
}

/// Where a project renders to: `-o`, or `<out-dir>/<stem>.<ext>`, or next to the project.
fn render_target(a: &RenderArgs, project: &Path) -> Result<PathBuf> {
    if let Some(o) = &a.out {
        if a.projects.len() > 1 {
            bail!("-o names one file: use --out-dir for several projects");
        }
        return Ok(o.clone());
    }
    let ext = a.format.as_deref().unwrap_or("wav").to_ascii_lowercase();
    Ok(match &a.out_dir {
        Some(dir) => {
            let stem = project
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "render".into());
            dir.join(format!("{stem}.{ext}"))
        }
        None => project.with_extension(ext),
    })
}

fn render_project(a: &RenderArgs, path: &Path) -> Result<serde_json::Value> {
    let project = open(path)?;
    let out = render_target(a, path)?;
    let (from, to) = match render::range_of(&project, a.section.as_deref(), a.loop_region)? {
        Some((f, t)) => (f, Some(t)),
        None => (a.from, a.to),
    };
    let opts = render::RenderOptions {
        format: a.format.as_deref().map(render::Format::parse).transpose()?,
        bits: a.bits.clone(),
        sample_rate: a.rate,
        from_beats: from,
        to_beats: to,
        tail_seconds: a.tail,
        mix: !a.no_mix,
        stems: a.stems,
        tracks: a.tracks.clone(),
        master_fx_on_stems: !a.stems_dry_master,
        normalize_db: a.normalize,
        lufs: a.lufs,
        ceiling_db: a.ceiling,
        fixed_gain_db: None,
        tags: (!a.no_tags).then(|| tags::Tags {
            title: a.title.clone(),
            // The project's own credits when the command line names none.
            artist: a
                .artist
                .clone()
                .or_else(|| Some(project.info.artist.clone()).filter(|s| !s.trim().is_empty())),
            album: a.album.clone(),
            comment: a.comment.clone(),
            bpm: Some(project.tempo_bpm),
            track_number: None,
        }),
    };
    let base = base_dir(path);
    Ok(if a.split_sections {
        let sections = render::render_sections(&project, base.as_deref(), &out, &opts)?;
        json!({ "project": path, "sections": sections })
    } else {
        let mut v = serde_json::to_value(render::render(&project, base.as_deref(), &out, &opts)?)?;
        if a.projects.len() > 1 || a.watch {
            v["project"] = json!(path);
        }
        v
    })
}

fn cmd_render(a: &RenderArgs) -> Result<i32> {
    if !a.watch {
        let mut all = Vec::new();
        for p in &a.projects {
            all.push(render_project(a, p)?);
        }
        if all.len() == 1 {
            print_json(&all.pop().unwrap());
        } else {
            print_json(&serde_json::Value::Array(all));
        }
        return Ok(0);
    }
    // Watch: render each project now, then again whenever its file changes.
    let mtime = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let mut seen: Vec<Option<std::time::SystemTime>> = vec![None; a.projects.len()];
    let mut renders = 0;
    eprintln!("watching {} project(s); Ctrl-C stops", a.projects.len());
    loop {
        for (i, p) in a.projects.iter().enumerate() {
            let now = mtime(p);
            if now.is_none() || now == seen[i] {
                continue;
            }
            seen[i] = now;
            match render_project(a, p) {
                Ok(v) => out(&format!(
                    "{}\n",
                    serde_json::to_string(&v).unwrap_or_default()
                )),
                Err(e) => eprintln!("nervess: {}: {e:#}", p.display()),
            }
            renders += 1;
            if a.watch_count.is_some_and(|n| renders >= n) {
                return Ok(0);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
}

fn cmd_run(a: RunArgs) -> Result<i32> {
    let text = if a.commands.as_os_str() == "-" {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        s
    } else {
        std::fs::read_to_string(&a.commands)
            .with_context(|| format!("reading {}", a.commands.display()))?
    };
    let project_path = studio_files::project::with_extension(&a.project);
    let project = if !project_path.exists() && a.new {
        new_project(&project_path)
    } else {
        open(&project_path)?
    };
    let raw = run::parse(&text)?;
    let count = raw.len();
    let actor = a.agent.map_or_else(Actor::human, Actor::agent);
    let mut session = Session::new(project.clone());
    if let Some(log) = &a.log {
        let log = studio_log::ActionLog::open(log)
            .with_context(|| format!("opening the action log {}", log.display()))?;
        session = session.with_sink(Box::new(log));
    }
    let (created, each) = if a.keep_going {
        let each = run::execute_each(&mut session, &actor, raw);
        let created: Vec<Vec<studio_core::Id>> = each.iter().map(|e| e.created.clone()).collect();
        (created, Some(each))
    } else {
        let (commands, created) = run::resolve(&project, raw)?;
        run::execute(&mut session, &actor, commands)?;
        (created, None)
    };
    let failed = each
        .as_ref()
        .map_or(0, |e| e.iter().filter(|x| !x.ok).count());
    let problems = validate::validate(session.project(), base_dir(&project_path).as_deref());
    let saved = if a.dry_run {
        None
    } else {
        let out = a.out.unwrap_or(project_path);
        Some(studio_files::project::save(&out, session.project())?)
    };
    let mut report = json!({
        "saved": saved,
        "commands": count,
        "created": created,
        "errors": problems.errors,
        "warnings": problems.warnings,
        "problems": problems.problems,
    });
    if let Some(each) = each {
        report["failed"] = json!(failed);
        report["results"] = serde_json::to_value(&each)?;
    }
    print_json(&report);
    Ok((failed > 0) as i32)
}

fn cmd_midi(a: MidiArgs) -> Result<i32> {
    let (project, base) = match &a.into {
        Some(p) => (open(p)?, Some(p.clone())),
        None => (Project::default(), None),
    };
    let out = match (&a.out, &base) {
        (Some(o), _) => studio_files::project::with_extension(o),
        (None, Some(b)) => b.clone(),
        (None, None) => a.midi.with_extension(studio_files::project::EXTENSION),
    };
    if !a.info && base.as_ref() != Some(&out) && out.exists() && !a.force {
        bail!("{} exists (--force to replace it)", out.display());
    }
    let opts = studio_files::midi::ImportOptions {
        at: a.at,
        instrument: a.instrument,
        drum_instrument: a.drums,
        set_tempo: None,
    };
    for kind in [&opts.instrument, &opts.drum_instrument]
        .into_iter()
        .flatten()
    {
        if studio_engine::device_info(kind).is_none() {
            bail!("unknown instrument {kind:?} (see `nervess devices --role instrument`)");
        }
    }
    let import = studio_files::midi::import_file(&project, &a.midi, &opts)?;
    if a.info {
        // The import applied to a scratch copy: what each part would become.
        let mut scratch = project.clone();
        for c in &import.commands {
            studio_core::apply(&mut scratch, c).map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        let parts: Vec<serde_json::Value> = scratch
            .tracks
            .iter()
            .filter(|t| !project.tracks.iter().any(|x| x.id == t.id))
            .map(|t| {
                let notes: Vec<&studio_core::Note> = scratch
                    .clips
                    .iter()
                    .filter(|c| c.track == t.id)
                    .flat_map(|c| match &c.content {
                        studio_core::ClipContent::Midi { notes } => notes.iter().collect(),
                        _ => Vec::new(),
                    })
                    .collect();
                let lo = notes.iter().map(|n| n.pitch).min();
                let hi = notes.iter().map(|n| n.pitch).max();
                json!({
                    "name": t.name,
                    "instrument": t.instrument.as_ref().map(|d| d.kind.clone()),
                    "notes": notes.len(),
                    "lowest": lo,
                    "highest": hi,
                })
            })
            .collect();
        print_json(&json!({
            "file": a.midi,
            "tracks": parts,
            "notes": import.notes,
            "tempo_bpm": import.tempo_bpm,
            "length_beats": import.length_beats,
        }));
        return Ok(0);
    }
    let mut session = Session::new(project);
    let mut commands = Vec::new();
    if base.is_none() {
        let name = a
            .midi
            .file_stem()
            .map_or("Untitled".into(), |s| s.to_string_lossy().into_owned());
        commands.push(Command::SetProjectName { name });
    }
    commands.extend(import.commands);
    session
        .execute_batch(&Actor::human(), Source::Script, commands)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let saved = studio_files::project::save(&out, session.project())?;
    print_json(&json!({
        "saved": saved,
        "tracks": import.tracks,
        "notes": import.notes,
        "tempo_bpm": import.tempo_bpm,
        "length_beats": import.length_beats,
    }));
    Ok(0)
}

fn device_label(d: &studio_core::Device) -> serde_json::Value {
    json!({ "id": d.id, "kind": d.kind, "name": d.name, "bypass": d.bypass })
}

fn info_json(p: &Project) -> serde_json::Value {
    json!({
        "name": p.name,
        "tempo_bpm": p.tempo_bpm,
        "time_signature": format!("{}/{}", p.time_signature.0, p.time_signature.1),
        "length_beats": p.length_beats(),
        "length_seconds": (p.beats_to_seconds(p.length_beats()) * 100.0).round() / 100.0,
        "markers": p.markers.iter().map(|m| json!({"beat": m.beat, "name": m.name})).collect::<Vec<_>>(),
        "sections": info::sections(p),
        "loop_region": p.loop_region,
        "tempo_changes": p.tempo_changes.iter().map(|t| json!({"beat": t.beat, "bpm": t.bpm})).collect::<Vec<_>>(),
        "totals": info::totals(p),
        "master": p.master.effects.iter().map(device_label).collect::<Vec<_>>(),
        "tracks": p.tracks.iter().map(|t| {
            let clips: Vec<_> = p.clips.iter().filter(|c| c.track == t.id).collect();
            let notes: usize = clips.iter().map(|c| match &c.content {
                studio_core::ClipContent::Midi { notes } => notes.len(),
                _ => 0,
            }).sum();
            json!({
                "id": t.id,
                "name": t.name,
                "kind": t.kind,
                "instrument": t.instrument.as_ref().map(device_label),
                "effects": t.bus.effects.iter().map(device_label).collect::<Vec<_>>(),
                "volume_db": t.bus.volume_db,
                "pan": t.bus.pan,
                "mute": t.mute,
                "solo": t.solo,
                "clips": clips.len(),
                "notes": notes,
            })
        }).collect::<Vec<_>>(),
    })
}

fn info_markdown(p: &Project) -> String {
    let mut s = format!(
        "# {}\n\n{} BPM, {}/{}, {:.1} beats ({:.1} s)\n\n| Id | Track | Kind | Instrument | Effects | Clips | Vol | Pan |\n|---|---|---|---|---|---|---|---|\n",
        p.name,
        p.tempo_bpm,
        p.time_signature.0,
        p.time_signature.1,
        p.length_beats(),
        p.beats_to_seconds(p.length_beats())
    );
    for t in &p.tracks {
        let fx: Vec<_> = t.bus.effects.iter().map(|d| d.kind.as_str()).collect();
        s.push_str(&format!(
            "| {} | {} | {:?} | {} | {} | {} | {} dB | {} |\n",
            t.id,
            t.name,
            t.kind,
            t.instrument.as_ref().map_or("-", |d| d.kind.as_str()),
            if fx.is_empty() {
                "-".into()
            } else {
                fx.join(", ")
            },
            p.clips.iter().filter(|c| c.track == t.id).count(),
            t.bus.volume_db,
            t.bus.pan
        ));
    }
    if !p.master.effects.is_empty() {
        let fx: Vec<_> = p.master.effects.iter().map(|d| d.kind.as_str()).collect();
        s.push_str(&format!("\nMaster: {}\n", fx.join(", ")));
    }
    s.push_str(&info::sections_markdown(p));
    s
}
