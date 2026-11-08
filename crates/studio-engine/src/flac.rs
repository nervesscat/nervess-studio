//! A small FLAC encoder (for bounces and the sample library): fixed 4096-frame blocks, the better of independent or left/side
//! stereo per block, fixed linear predictors (order 0 to 4) or verbatim per channel, and
//! partitioned Rice coding of the residual. Lossless at 16 or 24 bits; no MD5 (allowed: zero
//! means "not computed").

use crate::Stereo;
use std::path::Path;

const BLOCK: usize = 4096;
const MAX_PARTITION_ORDER: u32 = 6;

/// Quantises stereo float audio to integers at `bits` (16 with TPDF dither, or 24).
pub fn quantize(audio: &Stereo, bits: u32) -> [Vec<i32>; 2] {
    let full = ((1i64 << (bits - 1)) - 1) as f32;
    let lo = -(1i64 << (bits - 1)) as f32;
    let mut seed = 0x2545_f491u32;
    let mut rand = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    let dither = bits <= 16;
    let mut q = |ch: &[f32]| -> Vec<i32> {
        ch.iter()
            .map(|&s| {
                let d = if dither { rand() - rand() } else { 0.0 };
                (s.clamp(-1.0, 1.0) * full + d).round().clamp(lo, full) as i32
            })
            .collect()
    };
    [q(&audio.left), q(&audio.right)]
}

/// Writes stereo audio as FLAC at 16 or 24 bits.
pub fn write(path: &Path, audio: &Stereo, bits: u32) -> std::io::Result<()> {
    std::fs::write(path, encode(audio, bits))
}

pub fn encode(audio: &Stereo, bits: u32) -> Vec<u8> {
    assert!(bits == 16 || bits == 24, "FLAC is written at 16 or 24 bits");
    let [left, right] = quantize(audio, bits);
    encode_ints(&left, &right, audio.sample_rate, bits)
}

/// Encodes two channels of integer samples (each within `bits`).
pub fn encode_ints(left: &[i32], right: &[i32], sample_rate: u32, bits: u32) -> Vec<u8> {
    let n = left.len().min(right.len());
    let mut frames = Vec::new();
    let (mut min_frame, mut max_frame) = (u32::MAX, 0u32);
    for (i, start) in (0..n).step_by(BLOCK).enumerate() {
        let end = (start + BLOCK).min(n);
        let frame = encode_frame(i as u64, &left[start..end], &right[start..end], bits);
        min_frame = min_frame.min(frame.len() as u32);
        max_frame = max_frame.max(frame.len() as u32);
        frames.extend_from_slice(&frame);
    }
    if n == 0 {
        min_frame = 0;
    }

    let mut w = BitWriter::default();
    w.bytes(b"fLaC");
    w.bits(1, 1); // last metadata block
    w.bits(0, 7); // STREAMINFO
    w.bits(34, 24);
    let block = BLOCK.min(n.max(16)) as u64;
    w.bits(block, 16);
    w.bits(block, 16);
    w.bits(min_frame as u64, 24);
    w.bits(max_frame as u64, 24);
    w.bits(sample_rate as u64, 20);
    w.bits(1, 3); // two channels
    w.bits(bits as u64 - 1, 5);
    w.bits(n as u64, 36);
    w.bytes(&[0; 16]); // MD5 not computed
    let mut out = w.finish();
    out.extend_from_slice(&frames);
    out
}

fn encode_frame(number: u64, left: &[i32], right: &[i32], bits: u32) -> Vec<u8> {
    let n = left.len();
    // Independent stereo, or left plus side (left - right, one bit wider).
    let side: Vec<i32> = left.iter().zip(right).map(|(l, r)| l - r).collect();
    let l = plan(left, bits);
    let r = plan(right, bits);
    let s = plan(&side, bits + 1);
    let left_side = s.bits < r.bits;

    let mut w = BitWriter::default();
    w.bits(0b11_1111_1111_1110, 14);
    w.bits(0, 1);
    w.bits(0, 1); // fixed block size
    w.bits(0b0111, 4); // block size - 1 in 16 bits after the header
    w.bits(0b0000, 4); // sample rate from STREAMINFO
    w.bits(if left_side { 0b1000 } else { 0b0001 }, 4);
    w.bits(if bits == 16 { 0b100 } else { 0b110 }, 3);
    w.bits(0, 1);
    for b in utf8_number(number) {
        w.bits(b as u64, 8);
    }
    w.bits(n as u64 - 1, 16);
    let crc = crc8(&w.out);
    w.bits(crc as u64, 8);

    write_subframe(&mut w, left, bits, &l);
    if left_side {
        write_subframe(&mut w, &side, bits + 1, &s);
    } else {
        write_subframe(&mut w, right, bits, &r);
    }
    let mut out = w.finish();
    let crc = crc16(&out);
    out.extend_from_slice(&crc.to_be_bytes());
    out
}

/// How one channel of a block is coded, and its size in bits.
struct Plan {
    kind: Kind,
    bits: u64,
}

enum Kind {
    Constant,
    Verbatim,
    Fixed {
        order: usize,
        partition_order: u32,
        params: Vec<u32>,
    },
}

fn predict_error(x: &impl Fn(usize) -> i64, i: usize, order: usize) -> i64 {
    match order {
        0 => x(i),
        1 => x(i) - x(i - 1),
        2 => x(i) - 2 * x(i - 1) + x(i - 2),
        3 => x(i) - 3 * x(i - 1) + 3 * x(i - 2) - x(i - 3),
        _ => x(i) - 4 * x(i - 1) + 6 * x(i - 2) - 4 * x(i - 3) + x(i - 4),
    }
}

fn residuals(x: &[i32], order: usize) -> Vec<u64> {
    let f = |i: usize| x[i] as i64;
    (order..x.len())
        .map(|i| zigzag(predict_error(&f, i, order)))
        .collect()
}

fn zigzag(r: i64) -> u64 {
    ((r << 1) ^ (r >> 63)) as u64
}

/// The Rice parameter for a partition with `count` values summing to `sum`, and its cost.
fn rice_param(sum: u64, count: usize, max: u32) -> (u32, u64) {
    if count == 0 {
        return (0, 0);
    }
    let mean = sum / count as u64;
    let guess = if mean == 0 {
        0
    } else {
        63 - mean.leading_zeros()
    };
    let cost = |k: u32| count as u64 * (k as u64 + 1) + (sum >> k);
    let mut best = (guess.min(max), cost(guess.min(max)));
    for k in [guess.saturating_sub(1), guess + 1] {
        let k = k.min(max);
        if cost(k) < best.1 {
            best = (k, cost(k));
        }
    }
    best
}

fn plan(x: &[i32], bits: u32) -> Plan {
    let n = x.len();
    let header = 8u64;
    if x.iter().all(|&v| v == x[0]) {
        return Plan {
            kind: Kind::Constant,
            bits: header + bits as u64,
        };
    }
    let mut best = Plan {
        kind: Kind::Verbatim,
        bits: header + n as u64 * bits as u64,
    };
    for order in 0..=4usize.min(n.saturating_sub(1)) {
        let u = residuals(x, order);
        for p in 0..=MAX_PARTITION_ORDER {
            let parts = 1usize << p;
            if !n.is_multiple_of(parts) || n / parts <= order {
                break;
            }
            let per = n / parts;
            let mut params = Vec::with_capacity(parts);
            let mut cost = 0u64;
            let mut at = 0;
            for i in 0..parts {
                let count = if i == 0 { per - order } else { per };
                let sum: u64 = u[at..at + count].iter().sum();
                at += count;
                let (k, c) = rice_param(sum, count, 30);
                params.push(k);
                cost += c;
            }
            let wide = params.iter().any(|&k| k > 14);
            let total = header
                + order as u64 * bits as u64
                + 6
                + parts as u64 * if wide { 5 } else { 4 }
                + cost;
            if total < best.bits {
                best = Plan {
                    kind: Kind::Fixed {
                        order,
                        partition_order: p,
                        params,
                    },
                    bits: total,
                };
            }
        }
    }
    best
}

fn write_subframe(w: &mut BitWriter, x: &[i32], bits: u32, plan: &Plan) {
    let signed = |w: &mut BitWriter, v: i32| w.bits((v as i64 as u64) & mask(bits), bits);
    match &plan.kind {
        Kind::Constant => {
            w.bits(0, 8);
            signed(w, x[0]);
        }
        Kind::Verbatim => {
            w.bits(0b0000_0010, 8);
            for &v in x {
                signed(w, v);
            }
        }
        Kind::Fixed {
            order,
            partition_order,
            params,
        } => {
            w.bits(0, 1);
            w.bits(0b001000 | *order as u64, 6);
            w.bits(0, 1);
            for &v in &x[..*order] {
                signed(w, v);
            }
            let wide = params.iter().any(|&k| k > 14);
            w.bits(wide as u64, 2);
            w.bits(*partition_order as u64, 4);
            let u = residuals(x, *order);
            let per = x.len() >> partition_order;
            let mut at = 0;
            for (i, &k) in params.iter().enumerate() {
                w.bits(k as u64, if wide { 5 } else { 4 });
                let count = if i == 0 { per - order } else { per };
                for &v in &u[at..at + count] {
                    w.unary(v >> k);
                    w.bits(v & mask(k), k);
                }
                at += count;
            }
        }
    }
}

fn mask(bits: u32) -> u64 {
    if bits >= 64 {
        u64::MAX
    } else {
        (1u64 << bits) - 1
    }
}

/// A frame number in FLAC's UTF-8-like coding.
fn utf8_number(v: u64) -> Vec<u8> {
    if v < 0x80 {
        return vec![v as u8];
    }
    let mut cont = Vec::new();
    let mut v = v;
    let mut room = 6u32; // payload bits in the first byte for 2 bytes: 5; grows down per byte
    loop {
        cont.push(0x80 | (v & 0x3f) as u8);
        v >>= 6;
        room -= 1;
        if v < (1 << room) {
            break;
        }
    }
    let len = cont.len() + 1;
    let lead = (0xffu16 << (8 - len)) as u8 | v as u8;
    let mut out = vec![lead];
    out.extend(cont.into_iter().rev());
    out
}

fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &b in data {
        crc ^= b;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x8005
            } else {
                crc << 1
            };
        }
    }
    crc
}

#[derive(Default)]
struct BitWriter {
    out: Vec<u8>,
    acc: u64,
    fill: u32,
}

impl BitWriter {
    fn bits(&mut self, v: u64, n: u32) {
        for i in (0..n).rev() {
            self.acc = (self.acc << 1) | ((v >> i) & 1);
            self.fill += 1;
            if self.fill == 8 {
                self.out.push(self.acc as u8);
                self.acc = 0;
                self.fill = 0;
            }
        }
    }

    fn unary(&mut self, zeros: u64) {
        let mut z = zeros;
        while z >= 32 {
            self.bits(0, 32);
            z -= 32;
        }
        self.bits(1, z as u32 + 1);
    }

    fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.bits(x as u64, 8);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.fill > 0 {
            let pad = 8 - self.fill;
            self.bits(0, pad);
        }
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(bytes: &[u8]) -> (claxon::metadata::StreamInfo, Vec<i32>) {
        let mut r = claxon::FlacReader::new(std::io::Cursor::new(bytes)).unwrap();
        let info = r.streaminfo();
        let s = r.samples().collect::<Result<Vec<_>, _>>().unwrap();
        (info, s)
    }

    fn interleave(l: &[i32], r: &[i32]) -> Vec<i32> {
        l.iter().zip(r).flat_map(|(a, b)| [*a, *b]).collect()
    }

    #[test]
    fn round_trips_losslessly_at_16_and_24_bits() {
        for bits in [16u32, 24] {
            let full = (1i32 << (bits - 1)) - 1;
            let n = 10_000; // not a multiple of the block size
            let l: Vec<i32> = (0..n)
                .map(|i| ((i as f32 * 0.05).sin() * full as f32 * 0.9) as i32)
                .collect();
            // Noise-ish right channel, plus a full-scale square in places.
            let mut seed = 1u32;
            let r: Vec<i32> = (0..n)
                .map(|i| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    if i % 3000 < 50 {
                        if i % 2 == 0 {
                            full
                        } else {
                            -full - 1
                        }
                    } else {
                        (seed >> 8) as i32 % (full / 4)
                    }
                })
                .collect();
            let bytes = encode_ints(&l, &r, 48_000, bits);
            let (info, s) = decode(&bytes);
            assert_eq!(info.sample_rate, 48_000);
            assert_eq!(info.bits_per_sample, bits);
            assert_eq!(info.samples, Some(n as u64));
            assert_eq!(s, interleave(&l, &r));
        }
    }

    #[test]
    fn silence_and_mono_compress_and_decode() {
        let n = 48_000;
        let z = vec![0; n];
        let bytes = encode_ints(&z, &z, 44_100, 16);
        assert!(bytes.len() < 2_000, "{} bytes for silence", bytes.len());
        assert_eq!(decode(&bytes).1, interleave(&z, &z));

        let tone: Vec<i32> = (0..n)
            .map(|i| ((i as f32 * 0.01).sin() * 20_000.0) as i32)
            .collect();
        let bytes = encode_ints(&tone, &tone, 44_100, 16);
        assert!(bytes.len() < n * 2, "mono stereo uses left/side");
        assert_eq!(decode(&bytes).1, interleave(&tone, &tone));
    }

    #[test]
    fn wav_read_and_samplers_load_flac_by_extension() {
        let n = 4_800;
        let audio = Stereo {
            sample_rate: 48_000,
            left: (0..n).map(|i| (i as f32 * 0.03).sin() * 0.5).collect(),
            right: (0..n).map(|i| (i as f32 * 0.02).cos() * 0.25).collect(),
        };
        let dir = std::env::temp_dir().join(format!("studio-flac-read-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tone.FLAC");
        write(&path, &audio, 24).unwrap();
        let back = crate::wav::read(&path).unwrap();
        assert_eq!((back.sample_rate, back.len()), (48_000, n));
        for (a, b) in audio.left.iter().zip(&back.left) {
            assert!((a - b).abs() < 1e-5);
        }
        assert!((audio.right[100] - back.right[100]).abs() < 1e-5);
        let buf = studio_synths::sampler::load_wav(&path).unwrap();
        assert_eq!((buf.len(), buf.rate), (n, 48_000.0));
        assert!(studio_synths::sampler::is_audio_file(&path));
        assert!(crate::wav::read(&dir.join("nope.flac")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn frame_numbers_code_like_utf8() {
        assert_eq!(utf8_number(0x7f), vec![0x7f]);
        assert_eq!(utf8_number(0x80), vec![0xc2, 0x80]);
        assert_eq!(utf8_number(0x7ff), vec![0xdf, 0xbf]);
        assert_eq!(utf8_number(0x800), vec![0xe0, 0xa0, 0x80]);
    }
}
