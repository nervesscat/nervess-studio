# Adding an effect

A built-in effect is one module in `crates/studio-fx/src/` plus one line in that crate's
`REGISTRY`. As with instruments, the module's `INFO` is the only place its parameters are named;
the UI, the MCP tools and the generated manual read them from there.

The reference effect is `crates/studio-fx/src/bitcrush.rs` (`fx.bitcrush`). For tempo sync see
`delay.rs` (`fx.delay`); for latency, `limiter.rs` (`fx.limiter`); for presets, almost any of
them.

Read [adding-a-synth.md](adding-a-synth.md) first: `DeviceInfo`, `ParamInfo`, units, groups,
presets and the audio-thread rules are the same. The differences are the trait and the role
(`DeviceRole::Effect`, kind `"fx.<name>"`).

## The `Effect` trait

```rust
pub trait Effect: Send {
    fn info(&self) -> &'static DeviceInfo;
    fn set_param(&mut self, id: &str, value: f32);
    /// Processes the block in place.
    fn process(&mut self, left: &mut [f32], right: &mut [f32]);
    /// Clears delay lines and other state (on transport stop / seek).
    fn reset(&mut self);
    /// Samples of latency it adds, for delay compensation.
    fn latency(&self) -> usize { 0 }
    /// The project tempo, for tempo-synced effects (delays, LFOs). Called by the engine before
    /// processing whenever the tempo changes, and once after the effect is created. Must not
    /// allocate (it may be called on the audio thread).
    fn set_tempo(&mut self, _bpm: f32) {}
    fn presets(&self) -> &'static [Preset] { &[] }
    fn set_data(&mut self, _key: &str, _value: &str) {}
    fn take_data(&mut self) -> Vec<(String, String)> { Vec::new() }
}
```

- **`process`** works in place: read `left`/`right`, write the result back. Blocks are at most
  `studio_engine::BLOCK` (256) frames. Audio thread: no allocation, locks, blocking or I/O.
- **`reset`** clears state (delay lines, envelopes, filter memories) so nothing from before a
  stop or seek leaks out. `Renderer::panic` calls it. Audio thread too.
- **`set_tempo`** gets the project tempo once after creation (`Syncer::prepare`) and again
  whenever it changes (`Renderer::apply`, on the audio thread): recompute synced times there,
  without allocating. Clamp the value; `delay.rs` keeps `bpm.clamp(20.0, 999.0)`.
- **`latency`** reports added delay in samples (the limiter returns its lookahead). The engine
  does not compensate for it yet (latency compensation is on the roadmap), but report it
  honestly so it will work when it does.
- **Bypass is not your job.** A device's `bypass` flag is handled by the renderer, which skips
  bypassed effects; do not add a bypass parameter. Do add a `mix` (dry/wet) where it makes sense:
  most effects here have one.
- `set_data` / `take_data` run off the audio thread and may allocate (string data, such as a
  hosted plugin's state).

## A minimal example: a tempo-synced tremolo

```rust
//! Tremolo: amplitude modulation by a sine LFO, free or synced to the tempo.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{Smoother, TAU};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.tremolo",
    name: "Tremolo",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Amplitude tremolo, free in Hz or synced to the beat: surf guitar to pulsing pads.",
    params: &[
        ParamInfo::new("sync", "Sync", 0.0, 1.0, 1.0, Unit::Toggle).group("Rate"),
        ParamInfo::choice("division", "Division", &["1/4", "1/8", "1/16"], 1).group("Rate"),
        ParamInfo::new("rate", "Rate", 0.1, 20.0, 5.0, Unit::Hz).group("Rate"),
        ParamInfo::new("depth", "Depth", 0.0, 1.0, 0.5, Unit::Normal),
    ],
};

static PRESETS: &[Preset] = &[
    Preset { name: "Surf", tags: &["guitar", "60s", "fast"], params: &[("sync", 0.0), ("rate", 7.0), ("depth", 0.6)] },
    Preset { name: "Pulse Pad", tags: &["pad", "rhythmic", "synced"], params: &[("division", 2.0), ("depth", 0.9)] },
];

pub struct Tremolo {
    sr: f32,
    bpm: f32,
    sync: bool,
    division: usize,
    rate: f32,
    phase: f32,
    step: f32,
    depth: Smoother,
}

impl Tremolo {
    pub fn new(sample_rate: f32) -> Self {
        let mut t = Self {
            sr: sample_rate,
            bpm: 120.0,
            sync: true,
            division: 1,
            rate: 5.0,
            phase: 0.0,
            step: 0.0,
            depth: Smoother::new(0.5, 10.0, sample_rate),
        };
        t.update_rate();
        t
    }

    fn update_rate(&mut self) {
        let hz = if self.sync {
            // Cycles per beat: a quarter is 1, an eighth 2, a sixteenth 4.
            self.bpm / 60.0 * [1.0, 2.0, 4.0][self.division.min(2)]
        } else {
            self.rate
        };
        self.step = hz / self.sr;
    }
}

impl Effect for Tremolo {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "sync" => self.sync = value >= 0.5,
            "division" => self.division = value.round().clamp(0.0, 2.0) as usize,
            "rate" => self.rate = value.clamp(0.1, 20.0),
            "depth" => self.depth.target = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.update_rate();
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
        self.update_rate();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let lfo = 0.5 + 0.5 * (self.phase * TAU).sin();
            let gain = 1.0 - self.depth.next() * lfo;
            *l *= gain;
            *r *= gain;
            self.phase += self.step;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
        }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        self.depth.snap();
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}
```

(A `sin` per sample is fine for one LFO; per voice in a synth, prefer `studio_dsp::Lfo` or a
table, as [`../PERFORMANCE.md`](../PERFORMANCE.md) advises.)

## Register it

In `crates/studio-fx/src/lib.rs`:

```rust
pub mod tremolo;

pub static REGISTRY: &[(&DeviceInfo, fn(f32) -> Box<dyn Effect>)] = &[
    // ...
    (&tremolo::INFO, |sr| Box::new(tremolo::Tremolo::new(sr))),
];
```

`studio_fx::infos()` and `studio_fx::create(kind, sr)` read it; the engine, server, MCP and UI
pick it up from there.

## Tests

Effects are tested by feeding a known signal and measuring the output. Patterns from the
existing modules: an impulse to find an echo (`delay.rs`'s `first_echo`), timing at two tempos
via `set_tempo`, feedback that stays bounded and dies away, presets that use real parameters in
range (`limiter.rs`'s `presets_use_real_params_in_range`). Keep renders at or under 1 s at
48 kHz.

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synced_rate_follows_the_tempo_and_depth_zero_is_transparent() {
        let mut t = Tremolo::new(48_000.0);
        t.set_param("division", 0.0); // quarter notes
        t.set_tempo(120.0);
        assert!((t.step * 48_000.0 - 2.0).abs() < 1e-4); // 2 Hz at 120 bpm
        t.set_tempo(60.0);
        assert!((t.step * 48_000.0 - 1.0).abs() < 1e-4);

        t.set_param("depth", 0.0);
        t.reset();
        let (mut l, mut r) = (vec![0.5; 4_800], vec![0.5; 4_800]);
        t.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| (x - 0.5).abs() < 1e-6));
    }

    #[test]
    fn presets_use_real_params_in_range() {
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!((info.min..=info.max).contains(v), "{} {id}", p.name);
            }
        }
    }
}
```

```sh
export PATH=$HOME/.cargo/bin:$PATH
cargo test -p studio-fx tremolo
cargo fmt --all
```

Then regenerate the manual (`cargo run --manifest-path docs/tools/docgen/Cargo.toml`; the
generator is being added in a parallel change, and CI checks the generated pages are current).
`studio-bench`'s stress project puts every registered effect on a bus, so its real-time-safety
test covers the new one in CI.

## Checklist

- [ ] `crates/studio-fx/src/<name>.rs` with `INFO` (kind `fx.<name>`, `DeviceRole::Effect`) and
      an `Effect` impl; `reset` clears every bit of state
- [ ] `process`, `reset`, `set_param`, `set_tempo` do not allocate, lock or block
- [ ] `latency` reported if the effect delays the signal
- [ ] Presets with tags; one `REGISTRY` line
- [ ] Tests; `cargo test -p studio-fx`; `cargo fmt --all`; manual regenerated
