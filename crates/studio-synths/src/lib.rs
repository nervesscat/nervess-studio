//! Built-in instruments. One module per instrument; each exposes `INFO` and a type implementing
//! [`Instrument`]. Register new ones in [`REGISTRY`].

use studio_device::{DeviceInfo, Instrument};

pub mod acid;
pub mod additive;
pub mod alphajuno;
pub mod amiga;
pub mod arp;
pub mod automap;
pub mod bankref;
pub mod basic;
pub mod chip;
pub(crate) mod chipseq;
pub mod cs80;
pub mod cz;
pub mod drumkit;
pub mod drummachine;
pub mod drums;
pub mod drumsampler;
pub mod dx;
pub mod external;
pub mod factory;
pub mod fm4;
pub mod gameboy;
pub mod jupiter;
pub mod jx8p;
pub mod matrix;
pub mod memorymoog;
pub mod mono;
pub mod monopoly;
pub mod ms20;
pub mod multisampler;
pub mod obx;
pub mod odyssey;
pub mod organ;
pub mod poly;
pub mod polysix;
pub mod proone;
pub mod prophet;
pub mod retro;
pub mod sampler;
pub mod sem;
pub mod sf2;
pub mod sfz;
pub mod sh101;
pub mod sid;
pub mod slicer;
pub mod stream;
pub mod strings;
pub mod taurus;
pub mod vector;
pub mod wave;
pub mod wheels;

/// Every built-in instrument: its info and a constructor taking the sample rate.
pub static REGISTRY: &[(&DeviceInfo, fn(f32) -> Box<dyn Instrument>)] = &[
    (&basic::INFO, |sr| Box::new(basic::Basic::new(sr))),
    (&external::INFO, |sr| Box::new(external::External::new(sr))),
    (&monopoly::INFO, |sr| Box::new(monopoly::MonoPoly::new(sr))),
    (&chip::INFO, |sr| Box::new(chip::Chip::new(sr))),
    (&proone::INFO, |sr| Box::new(proone::ProOne::new(sr))),
    (&mono::INFO, |sr| Box::new(mono::Mono::new(sr))),
    (&acid::INFO, |sr| Box::new(acid::Acid::new(sr))),
    (&ms20::INFO, |sr| Box::new(ms20::Ms20::new(sr))),
    (&odyssey::INFO, |sr| Box::new(odyssey::Odyssey::new(sr))),
    (&organ::INFO, |sr| Box::new(organ::Organ::new(sr))),
    (&memorymoog::INFO, |sr| {
        Box::new(memorymoog::Memorymoog::new(sr))
    }),
    (&poly::INFO, |sr| Box::new(poly::Poly::new(sr))),
    (&alphajuno::INFO, |sr| {
        Box::new(alphajuno::AlphaJuno::new(sr))
    }),
    (&prophet::INFO, |sr| Box::new(prophet::Prophet::new(sr))),
    (&cs80::INFO, |sr| Box::new(cs80::Cs80::new(sr))),
    (&obx::INFO, |sr| Box::new(obx::Obx::new(sr))),
    (&jupiter::INFO, |sr| Box::new(jupiter::Jupiter::new(sr))),
    (&polysix::INFO, |sr| Box::new(polysix::Polysix::new(sr))),
    (&drums::INFO, |sr| Box::new(drums::Drums::new(sr))),
    (&dx::INFO, |sr| Box::new(dx::Dx::new(sr))),
    (&matrix::INFO, |sr| Box::new(matrix::Matrix::new(sr))),
    (&fm4::INFO, |sr| Box::new(fm4::Fm4::new(sr))),
    (&strings::INFO, |sr| Box::new(strings::Strings::new(sr))),
    (&sid::INFO, |sr| Box::new(sid::Sid::new(sr))),
    (&sh101::INFO, |sr| Box::new(sh101::Sh101::new(sr))),
    (&wave::INFO, |sr| Box::new(wave::Wave::new(sr))),
    (&vector::INFO, |sr| Box::new(vector::Vector::new(sr))),
    (&sem::INFO, |sr| Box::new(sem::Sem::new(sr))),
    (&gameboy::INFO, |sr| Box::new(gameboy::Gameboy::new(sr))),
    (&jx8p::INFO, |sr| Box::new(jx8p::Jx8p::new(sr))),
    (&amiga::INFO, |sr| Box::new(amiga::Amiga::new(sr))),
    (&drumkit::INFO, |sr| Box::new(drumkit::DrumKit::new(sr))),
    (&taurus::INFO, |sr| Box::new(taurus::Taurus::new(sr))),
    (&sampler::INFO, |sr| Box::new(sampler::Sampler::new(sr))),
    (&drumsampler::INFO, |sr| {
        Box::new(drumsampler::DrumSampler::new(sr))
    }),
    (&drummachine::INFO, |sr| {
        Box::new(drummachine::DrumMachine::new(sr))
    }),
    (&additive::INFO, |sr| Box::new(additive::Additive::new(sr))),
    (&cz::INFO, |sr| Box::new(cz::Cz::new(sr))),
    (&slicer::INFO, |sr| Box::new(slicer::Slicer::new(sr))),
    (&multisampler::INFO, |sr| {
        Box::new(multisampler::Multisampler::new(sr))
    }),
];

pub fn infos() -> impl Iterator<Item = &'static DeviceInfo> {
    REGISTRY.iter().map(|(i, _)| *i)
}

pub fn create(kind: &str, sample_rate: f32) -> Option<Box<dyn Instrument>> {
    REGISTRY
        .iter()
        .find(|(i, _)| i.kind == kind)
        .map(|(_, make)| make(sample_rate))
}
