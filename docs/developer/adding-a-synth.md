# Adding a synth

A built-in instrument is one module in `crates/studio-synths/src/` plus one line in that crate's
`REGISTRY`. Nothing else in the codebase names its parameters: the UI's knobs, the MCP's
`list_devices` and `set_params`, the action log and the generated manual all read them from the
module's `INFO`.

The reference instrument is `crates/studio-synths/src/basic.rs` (`synth.basic`, 8 voices of
oscillator, state-variable filter and ADSR). Read it once; the retro synths (`poly.rs`, `mono.rs`,
`fm4.rs`, `chip.rs`...) are built the same way.

## 1. The module and its `INFO`

Create `crates/studio-synths/src/<name>.rs`. It exposes `pub static INFO: DeviceInfo` and a type
implementing `studio_device::Instrument`.

`DeviceInfo` (`crates/studio-device/src/lib.rs`):

| Field | Meaning |
| --- | --- |
| `kind` | Registry key, namespaced: `"synth.<name>"`. Saved in projects; never rename it. |
| `name` | Display name ("Poly", "FM4"). The MCP also resolves it as a short name. |
| `role` | `DeviceRole::Instrument` |
| `category` | Browser category: "Analog", "FM", "Chip", "Drums"... |
| `description` | One line on what it is and what it sounds like: agents choose sounds by it (`find_devices` searches it). |
| `params` | `&'static [ParamInfo]` |

`ParamInfo` is built with two `const fn`s and an optional `.group(..)`:

```rust
ParamInfo::new(id, name, min, max, default, unit)      // a number in `unit`
ParamInfo::choice(id, name, &["Sine", "Saw"], default) // an index 0..n-1, Unit::Choice
    .group("Filter")                                   // shown together in the UI
```

Rules for parameters:

- `id` is stable: it is what commands, saved projects and the action log use. Snake case,
  short: `"cutoff"`, `"osc2_freq"`, `"a_release"`.
- Values are plain `f32`s **in the unit given** (`Unit::Hz`, `Db`, `Ms`, `Seconds`,
  `Semitones`, `Cents`, `Ratio`, `Bpm`, `Normal` for 0..1, `Toggle` for 0/1, `Choice` for an
  index, `Generic`). The device converts internally (dB to gain, seconds to samples); the
  project stores what a human would read on the knob.
- `default` is what a fresh device sounds like, and what a parameter falls back to when a
  project does not set it: make it a usable sound.
- Groups matter for the UI: the device rack lays knobs out by group, and
  `ui/src/panels/DeviceRack/faces/detect.ts` picks an FM face for operator groups named
  "Op 1", "Op 2"... with an "Algorithm" choice. A look can also be hinted per kind in
  `FACE_HINTS` there (styling only; it never lists parameters).

## 2. The `Instrument` impl

```rust
pub trait Instrument: Send {
    fn info(&self) -> &'static DeviceInfo;
    fn set_param(&mut self, id: &str, value: f32);
    /// `velocity` is 0..1.
    fn note_on(&mut self, pitch: u8, velocity: f32);
    fn note_off(&mut self, pitch: u8);
    fn all_notes_off(&mut self);
    /// Adds this block's output into `left`/`right` (both the same length).
    fn render(&mut self, left: &mut [f32], right: &mut [f32]);
    fn presets(&self) -> &'static [Preset] { &[] }
    fn set_data(&mut self, _key: &str, _value: &str) {}
    fn take_data(&mut self) -> Vec<(String, String)> { Vec::new() }
}
```

Where each method runs, and what that allows:

| Method | Thread | Rules |
| --- | --- | --- |
| `new(sample_rate)` (yours) | control side (`Syncer::prepare`) | Allocate everything here: voices, buffers, tables. |
| `set_param`, `note_on`, `note_off`, `all_notes_off`, `render` | audio thread | **No allocation, no locks, no blocking, no I/O.** No `Vec::push` past capacity, no `String`, no `Box::new`, no `println!`. |
| `set_data`, `take_data` | control side | May allocate and do I/O (for string data such as a sample path). |

More on the audio thread:

- `render` **adds** into `left`/`right`; the renderer zeroes the buffers first. Blocks are at
  most `studio_engine::BLOCK` (256) frames.
- Ignore unknown parameter ids (`_ => {}`). `apply` only checks that a value is finite (the
  MCP's `set_params` also checks the range, the UI and raw `execute` may not), so clamp where an
  out-of-range value would blow up the DSP.
- Denormals are flushed for you (`FlushDenormals` around every block): no DC offsets needed.
- Update coefficients per block, not per sample, and smooth jumps with
  `studio_dsp::Smoother`. See the rules of thumb in [`../PERFORMANCE.md`](../PERFORMANCE.md).
- Use the blocks in `studio_dsp` (`PolyBlepOsc`, `Svf`, `Ladder`, `Adsr`, `Lfo`, `Glide`,
  `FmOp`, `Wavetable`...) rather than writing your own; a missing block goes in `studio-dsp`
  ([adding-a-dsp-block.md](adding-a-dsp-block.md)).

## 3. A minimal example

A one-voice square/sine beeper, complete. It follows `basic.rs` closely: the same `Adsr`,
`PolyBlepOsc` and `Waveform` from `studio_dsp`, the same helper functions from `studio_device`.

```rust
//! A one-voice square or sine beeper with an amp envelope: the smallest complete instrument.

use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{Adsr, PolyBlepOsc, Waveform};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.tone",
    name: "Tone",
    role: DeviceRole::Instrument,
    category: "Chip",
    description: "One-voice square or sine beeper with an amp envelope: blips and simple leads.",
    params: &[
        ParamInfo::choice("wave", "Wave", &["Square", "Sine"], 0).group("Osc"),
        ParamInfo::new("attack", "Attack", 0.0, 2.0, 0.002, Unit::Seconds).group("Amp"),
        ParamInfo::new("release", "Release", 0.0, 5.0, 0.15, Unit::Seconds).group("Amp"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, -12.0, Unit::Db),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Blip",
        tags: &["chip", "lead", "short", "8-bit"],
        params: &[("attack", 0.0), ("release", 0.05)],
    },
    Preset {
        name: "Soft Sine",
        tags: &["sine", "soft", "pad"],
        params: &[("wave", 1.0), ("attack", 0.3), ("release", 1.5)],
    },
];

pub struct Tone {
    sr: f32,
    osc: PolyBlepOsc,
    env: Adsr,
    pitch: Option<u8>,
    velocity: f32,
    attack: f32,
    release: f32,
    gain: f32,
}

impl Tone {
    pub fn new(sample_rate: f32) -> Self {
        let mut t = Self {
            sr: sample_rate,
            osc: PolyBlepOsc::new(Waveform::Square),
            env: Adsr::default(),
            pitch: None,
            velocity: 0.0,
            attack: 0.002,
            release: 0.15,
            gain: db_to_gain(-12.0),
        };
        t.update_env();
        t
    }

    fn update_env(&mut self) {
        self.env.set(self.attack, 0.0, 1.0, self.release, self.sr);
    }
}

impl Instrument for Tone {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "wave" => {
                self.osc.waveform = if value.round() as i32 == 1 {
                    Waveform::Sine
                } else {
                    Waveform::Square
                }
            }
            "attack" => self.attack = value.max(0.0),
            "release" => self.release = value.max(0.0),
            "gain" => self.gain = db_to_gain(value),
            _ => return,
        }
        self.update_env();
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.pitch = Some(pitch);
        self.velocity = velocity;
        self.osc.set_freq(midi_to_hz(pitch as f32), self.sr);
        self.env.gate_on();
    }

    fn note_off(&mut self, pitch: u8) {
        if self.pitch == Some(pitch) {
            self.env.gate_off();
        }
    }

    fn all_notes_off(&mut self) {
        self.env.gate_off();
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.env.is_active() {
            return;
        }
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let s = self.osc.next() * self.env.next() * self.velocity * self.gain;
            *l += s;
            *r += s;
        }
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}
```

Note what is *not* there: no allocation after `new`, no `String` building in `set_param`, and
nothing that depends on the block size.

## 4. Presets

A `Preset` is `{ name, tags, params: &'static [(&'static str, f32)] }`. Presets list only the
parameters they change: loading one (`apply_preset` over MCP, the rack's preset menu) resets
every other parameter to its default first (`studio_mcp::catalog::preset_params`), so a preset
is a complete sound.

- Tags are how agents and the browser find sounds (`find_devices` matches preset names and
  tags): use plain words for role ("bass", "pad", "lead", "keys"), character ("warm", "bright",
  "fat") and era or source ("80s", "juno", "acid").
- The existing synths ship roughly 8 to 16 presets each and test the count.
- Presets are read from an instance (`Instrument::presets(&self)`), and the MCP catalog and
  `/api/devices` instantiate each kind once at 48 kHz to list them, so keep `new` cheap.

## 5. Register it

In `crates/studio-synths/src/lib.rs` add the module and one `REGISTRY` line:

```rust
pub mod tone;

pub static REGISTRY: &[(&DeviceInfo, fn(f32) -> Box<dyn Instrument>)] = &[
    // ...
    (&tone::INFO, |sr| Box::new(tone::Tone::new(sr))),
];
```

That is all the wiring there is. `studio_synths::infos()` and `studio_synths::create(kind, sr)`
read the registry; `studio_engine::device_infos()` lists it for the server and MCP; the UI gets it
from `/api/devices`.

## 6. Tests

In the same file, a `#[cfg(test)] mod tests`. The pattern every synth follows (see
`basic.rs` and `mono.rs`): does a note make sound, does release end it, do the presets use real
parameters in range and still sound. Render short buffers (at most 1 s at 48 kHz).

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Tone::new(48_000.0);
        s.note_on(69, 1.0);
        let (mut l, mut r) = (vec![0.0; 4_800], vec![0.0; 4_800]);
        s.render(&mut l, &mut r);
        assert!(l.iter().all(|x| x.is_finite()));
        let p = peak(&l);
        assert!(p > 0.01 && p < 1.0, "peak {p}");
        s.note_off(69);
        for _ in 0..10 {
            l.fill(0.0);
            r.fill(0.0);
            s.render(&mut l, &mut r);
        }
        assert!(peak(&l) < 1e-3);
    }

    #[test]
    fn presets_are_valid_and_sound() {
        for preset in PRESETS {
            let mut s = Tone::new(48_000.0);
            for &(id, value) in preset.params {
                let p = INFO.params.iter().find(|p| p.id == id);
                let p = p.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!(value >= p.min && value <= p.max, "{}: {id}", preset.name);
                s.set_param(id, value);
            }
            s.note_on(60, 1.0);
            let (mut l, mut r) = (vec![0.0; 12_000], vec![0.0; 12_000]);
            s.render(&mut l, &mut r);
            assert!(peak(&l) > 0.01, "{}", preset.name);
        }
    }
}
```

Run only this crate (CI runs everything):

```sh
export PATH=$HOME/.cargo/bin:$PATH
cargo test -p studio-synths tone
cargo fmt --all
```

`crates/studio-bench` renders a stress project that cycles through every registered synth, and
its real-time-safety test (`cargo test -p studio-bench`) fails if `render_block` allocates.
Run it if you are unsure about your `render`; CI runs it anyway. If the new device is costly,
update the numbers in [`../PERFORMANCE.md`](../PERFORMANCE.md).

## 7. Regenerate the manual

The device pages in `docs/manual/devices/` and the MCP reference in `docs/manual/mcp/` are
generated from `INFO`, the presets and the tool schemas:

```sh
cargo run --manifest-path docs/tools/docgen/Cargo.toml
```

The generator is being added in a parallel change; CI checks that the generated pages are up to
date, so commit them with the synth.

## Checklist

- [ ] `crates/studio-synths/src/<name>.rs` with `INFO` (kind `synth.<name>`, a description that
      says what it sounds like) and an `Instrument` impl
- [ ] Nothing in `set_param` / `note_*` / `render` allocates, locks or blocks
- [ ] Presets with useful tags
- [ ] `pub mod` and one `REGISTRY` line in `lib.rs`
- [ ] Tests: makes sound, release ends it, presets valid; `cargo test -p studio-synths`
- [ ] `cargo fmt --all`; manual regenerated
