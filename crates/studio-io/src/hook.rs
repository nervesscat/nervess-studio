//! The engine's live hook as studio-io fills it: the metronome click and input monitoring.

use crate::audio::InputMonitor;
use crate::clock_out::{clock_out, ClockOut, ClockOutControl};
use crate::metronome::{Click, ClickControl};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Arc;
use studio_engine::{BlockInfo, LiveHook};

/// Monitors swapped in and out of a running hook.
const SWAPS: usize = 4;

/// The control side of a [`LiveAudio`] hook.
pub struct LiveAudioControl {
    pub click: ClickControl,
    /// MIDI clock out to external gear.
    pub clock: ClockOutControl,
    monitor_gain: Arc<AtomicU32>,
    to_audio: rtrb::Producer<Option<InputMonitor>>,
    from_audio: rtrb::Consumer<InputMonitor>,
}

impl LiveAudioControl {
    /// Monitoring level (linear; 0 = off).
    pub fn set_monitor_gain(&self, gain: f32) {
        let g = if gain.is_finite() {
            gain.clamp(0.0, 4.0)
        } else {
            0.0
        };
        self.monitor_gain.store(g.to_bits(), Relaxed);
    }

    pub fn monitor_gain(&self) -> f32 {
        f32::from_bits(self.monitor_gain.load(Relaxed))
    }

    /// Hands the hook a new input to monitor (or none); the old one comes back and is dropped
    /// here on a later call.
    pub fn set_monitor(&mut self, monitor: Option<InputMonitor>) {
        while self.from_audio.pop().is_ok() {}
        let _ = self.to_audio.push(monitor);
    }
}

/// What the engine runs after the mix each block: the click (master or cue) and the monitored
/// input (master). Never allocates, locks or blocks.
pub struct LiveAudio {
    click: Click,
    clock: ClockOut,
    cue: Option<usize>,
    control: ClickControl,
    monitor: Option<InputMonitor>,
    monitor_gain: Arc<AtomicU32>,
    from_control: rtrb::Consumer<Option<InputMonitor>>,
    to_control: rtrb::Producer<InputMonitor>,
}

/// Creates a hook for an engine running at `sample_rate`, and its control side.
pub fn live_audio(sample_rate: f32, click: ClickControl) -> (LiveAudio, LiveAudioControl) {
    let (tx, rx) = rtrb::RingBuffer::new(SWAPS);
    let (gtx, grx) = rtrb::RingBuffer::new(SWAPS);
    let gain = Arc::new(AtomicU32::new(0));
    let (clock, clock_control) = clock_out(sample_rate);
    (
        LiveAudio {
            click: click.click(sample_rate),
            clock,
            cue: click.cue_channel(),
            control: click.clone(),
            monitor: None,
            monitor_gain: gain.clone(),
            from_control: rx,
            to_control: gtx,
        },
        LiveAudioControl {
            click,
            clock: clock_control,
            monitor_gain: gain,
            to_audio: tx,
            from_audio: grx,
        },
    )
}

impl LiveHook for LiveAudio {
    fn process(
        &mut self,
        info: &BlockInfo,
        left: &mut [f32],
        right: &mut [f32],
        cue_left: &mut [f32],
        cue_right: &mut [f32],
    ) {
        // Take a new monitor only when the old one has somewhere to go.
        if self.to_control.slots() > 0 {
            if let Ok(m) = self.from_control.pop() {
                if let Some(old) = std::mem::replace(&mut self.monitor, m) {
                    let _ = self.to_control.push(old);
                }
            }
        }
        if let Some(m) = self.monitor.as_mut() {
            m.process(f32::from_bits(self.monitor_gain.load(Relaxed)), left, right);
        }
        self.clock.process(info);
        self.cue = self.control.cue_channel();
        if self.cue.is_some() {
            self.click.process(info, cue_left, cue_right);
        } else {
            self.click.process(info, left, right);
        }
    }

    fn cue_channel(&self) -> Option<usize> {
        self.cue
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{input, InputChannels};
    use studio_core::{ClickOutput, Metronome};

    #[test]
    fn the_hook_monitors_the_input_and_routes_the_click() {
        let click = ClickControl::default();
        let (mut hook, mut ctl) = live_audio(48_000.0, click.clone());
        let (mut tap, _input, mon) = input(
            48_000,
            InputChannels {
                first: 0,
                stereo: true,
            },
        );
        ctl.set_monitor(Some(InputMonitor::new(mon)));
        ctl.set_monitor_gain(1.0);
        tap.process(&[0.5f32; 2 * 64], 2);
        let info = BlockInfo {
            sample_rate: 48_000.0,
            frames: 64,
            playing: false,
            counting_in: false,
            position_beats: 0.0,
            beats_per_frame: 2.0 / 48_000.0,
            tempo_bpm: 120.0,
            beats_per_bar: 4.0,
        };
        let mut b = [[0f32; 64]; 4];
        let [l, r, cl, cr] = &mut b;
        hook.process(&info, l, r, cl, cr);
        assert!(l.iter().chain(r.iter()).all(|x| *x == 0.5));

        // The click on a cue pair: the main outs get none of it.
        click.set(&Metronome {
            enabled: true,
            output: ClickOutput::Cue { first: 2 },
            ..Metronome::default()
        });
        let playing = BlockInfo {
            playing: true,
            ..info
        };
        let mut b = [[0f32; 64]; 4];
        let [l, r, cl, cr] = &mut b;
        hook.process(&playing, l, r, cl, cr);
        assert_eq!(hook.cue_channel(), Some(2));
        assert!(l.iter().all(|x| *x == 0.0));
        assert!(cl.iter().any(|x| x.abs() > 0.01));

        // Swapping the monitor out hands the old one back.
        ctl.set_monitor(None);
        hook.process(&info, l, r, cl, cr);
        assert_eq!(ctl.from_audio.slots(), 1);
    }
}
