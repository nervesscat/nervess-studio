//! Built-in effects. One module per effect; each exposes `INFO` and a type implementing
//! [`Effect`]. Register new ones in [`REGISTRY`].

use studio_device::{DeviceInfo, Effect};

pub mod amp;
pub mod barberpole;
pub mod beat_repeat;
pub mod biphase;
pub mod bitcrush;
pub mod ce1;
pub mod channel_strip;
pub mod chorus;
pub mod clipper;
pub mod comb_filter;
pub mod compressor;
pub mod console;
pub mod deesser;
pub mod delay;
pub mod dimension;
pub mod doubler;
pub mod drive;
pub mod dual_filter;
pub mod ducker;
pub mod dynamic_eq;
pub mod ensemble;
pub mod eq;
pub mod exciter;
pub mod expander;
pub mod filter;
pub mod filter_seq;
pub mod flanger;
pub mod formant;
pub mod freeze;
pub mod freqshift;
pub mod gate;
pub mod gated_verb;
pub mod glue;
pub mod hall;
pub mod imager;
pub mod ladder;
pub mod limiter;
pub mod linear_eq;
pub mod lofi;
pub mod master_limiter;
pub mod ms20;
pub mod ms_eq;
pub mod multi_chorus;
pub mod multiband;
pub mod opto;
pub mod phaser;
pub mod pitch;
pub mod plate;
pub mod pro_eq;
pub mod ringmod;
pub mod rotary;
pub mod shimmer;
pub mod spring;
pub mod swell;
pub mod tape;
pub mod tape_echo;
pub mod tape_stop;
pub mod trance_gate;
pub mod transient;
pub mod tremolo;
pub mod univibe;
pub mod utility;
pub mod vibrato;
pub mod vintage_eq;
pub mod vocoder;
pub mod wah;
pub mod widener;

/// Every built-in effect: its info and a constructor taking the sample rate.
pub static REGISTRY: &[(&DeviceInfo, fn(f32) -> Box<dyn Effect>)] = &[
    (&bitcrush::INFO, |sr| Box::new(bitcrush::Bitcrush::new(sr))),
    (&beat_repeat::INFO, |sr| {
        Box::new(beat_repeat::BeatRepeat::new(sr))
    }),
    (&ce1::INFO, |sr| Box::new(ce1::Ce1::new(sr))),
    (&chorus::INFO, |sr| Box::new(chorus::Chorus::new(sr))),
    (&delay::INFO, |sr| Box::new(delay::Delay::new(sr))),
    (&shimmer::INFO, |sr| Box::new(shimmer::Shimmer::new(sr))),
    (&doubler::INFO, |sr| Box::new(doubler::Doubler::new(sr))),
    (&drive::INFO, |sr| Box::new(drive::Drive::new(sr))),
    (&dimension::INFO, |sr| {
        Box::new(dimension::Dimension::new(sr))
    }),
    (&multi_chorus::INFO, |sr| {
        Box::new(multi_chorus::MultiChorus::new(sr))
    }),
    (&ensemble::INFO, |sr| Box::new(ensemble::Ensemble::new(sr))),
    (&barberpole::INFO, |sr| {
        Box::new(barberpole::BarberPole::new(sr))
    }),
    (&flanger::INFO, |sr| Box::new(flanger::Flanger::new(sr))),
    (&wah::INFO, |sr| Box::new(wah::Wah::new(sr))),
    (&biphase::INFO, |sr| Box::new(biphase::BiPhase::new(sr))),
    (&phaser::INFO, |sr| Box::new(phaser::Phaser::new(sr))),
    (&pitch::INFO, |sr| Box::new(pitch::PitchShifter::new(sr))),
    (&univibe::INFO, |sr| Box::new(univibe::UniVibe::new(sr))),
    (&rotary::INFO, |sr| Box::new(rotary::Rotary::new(sr))),
    (&compressor::INFO, |sr| {
        Box::new(compressor::Compressor::new(sr))
    }),
    (&ducker::INFO, |sr| Box::new(ducker::Ducker::new(sr))),
    (&opto::INFO, |sr| Box::new(opto::Opto::new(sr))),
    (&gate::INFO, |sr| Box::new(gate::Gate::new(sr))),
    (&expander::INFO, |sr| Box::new(expander::Expander::new(sr))),
    (&eq::INFO, |sr| Box::new(eq::Eq::new(sr))),
    (&dual_filter::INFO, |sr| {
        Box::new(dual_filter::DualFilter::new(sr))
    }),
    (&dynamic_eq::INFO, |sr| {
        Box::new(dynamic_eq::DynamicEq::new(sr))
    }),
    (&linear_eq::INFO, |sr| {
        Box::new(linear_eq::LinearEq::new(sr))
    }),
    (&pro_eq::INFO, |sr| Box::new(pro_eq::ProEq::new(sr))),
    (&vintage_eq::INFO, |sr| {
        Box::new(vintage_eq::VintageEq::new(sr))
    }),
    (&ms_eq::INFO, |sr| Box::new(ms_eq::MsEq::new(sr))),
    (&lofi::INFO, |sr| Box::new(lofi::LoFi::new(sr))),
    (&clipper::INFO, |sr| Box::new(clipper::Clipper::new(sr))),
    (&limiter::INFO, |sr| Box::new(limiter::Limiter::new(sr))),
    (&master_limiter::INFO, |sr| {
        Box::new(master_limiter::MasterLimiter::new(sr))
    }),
    (&utility::INFO, |sr| Box::new(utility::Utility::new(sr))),
    (&ms20::INFO, |sr| Box::new(ms20::Ms20::new(sr))),
    (&imager::INFO, |sr| Box::new(imager::Imager::new(sr))),
    (&vibrato::INFO, |sr| Box::new(vibrato::Vibrato::new(sr))),
    (&filter::INFO, |sr| Box::new(filter::Filter::new(sr))),
    (&ladder::INFO, |sr| Box::new(ladder::LadderFilter::new(sr))),
    (&ms20::INFO, |sr| Box::new(ms20::Ms20::new(sr))),
    (&comb_filter::INFO, |sr| {
        Box::new(comb_filter::CombFilter::new(sr))
    }),
    (&filter_seq::INFO, |sr| {
        Box::new(filter_seq::FilterSeq::new(sr))
    }),
    (&transient::INFO, |sr| {
        Box::new(transient::Transient::new(sr))
    }),
    (&swell::INFO, |sr| Box::new(swell::Swell::new(sr))),
    (&tape_stop::INFO, |sr| {
        Box::new(tape_stop::TapeStop::new(sr))
    }),
    (&trance_gate::INFO, |sr| {
        Box::new(trance_gate::TranceGate::new(sr))
    }),
    (&tremolo::INFO, |sr| Box::new(tremolo::Tremolo::new(sr))),
    (&deesser::INFO, |sr| Box::new(deesser::DeEsser::new(sr))),
    (&tape::INFO, |sr| Box::new(tape::Tape::new(sr))),
    (&tape_echo::INFO, |sr| {
        Box::new(tape_echo::TapeEcho::new(sr))
    }),
    (&exciter::INFO, |sr| Box::new(exciter::Exciter::new(sr))),
    (&amp::INFO, |sr| Box::new(amp::Amp::new(sr))),
    (&multiband::INFO, |sr| {
        Box::new(multiband::Multiband::new(sr))
    }),
    (&hall::INFO, |sr| Box::new(hall::Hall::new(sr))),
    (&freeze::INFO, |sr| Box::new(freeze::Freeze::new(sr))),
    (&spring::INFO, |sr| Box::new(spring::SpringReverb::new(sr))),
    (&plate::INFO, |sr| Box::new(plate::PlateReverb::new(sr))),
    (&ringmod::INFO, |sr| Box::new(ringmod::RingMod::new(sr))),
    (&channel_strip::INFO, |sr| {
        Box::new(channel_strip::ChannelStrip::new(sr))
    }),
    (&gated_verb::INFO, |sr| {
        Box::new(gated_verb::GatedVerb::new(sr))
    }),
    (&glue::INFO, |sr| Box::new(glue::Glue::new(sr))),
    (&console::INFO, |sr| Box::new(console::Console::new(sr))),
    (&vocoder::INFO, |sr| Box::new(vocoder::Vocoder::new(sr))),
    (&widener::INFO, |sr| Box::new(widener::Widener::new(sr))),
    (&freqshift::INFO, |sr| {
        Box::new(freqshift::FreqShift::new(sr))
    }),
    (&formant::INFO, |sr| Box::new(formant::Formant::new(sr))),
];

pub fn infos() -> impl Iterator<Item = &'static DeviceInfo> {
    REGISTRY.iter().map(|(i, _)| *i)
}

pub fn create(kind: &str, sample_rate: f32) -> Option<Box<dyn Effect>> {
    REGISTRY
        .iter()
        .find(|(i, _)| i.kind == kind)
        .map(|(_, make)| make(sample_rate))
}
