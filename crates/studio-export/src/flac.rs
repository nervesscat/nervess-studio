//! FLAC: fixed 4096-frame blocks, the better of independent or left/side stereo per block,
//! fixed linear predictors (order 0 to 4) or verbatim per channel, and partitioned Rice coding
//! of the residual; mono or stereo at 16 or 24 bits. Tags go in a VORBIS_COMMENT block and the
//! cover in a PICTURE block. STREAMINFO carries the MD5 of the audio, so `flac -t` and players
//! can verify the file.

use crate::metadata::Tags;

const BLOCK: usize = 4096;
const MAX_PARTITION_ORDER: u32 = 6;

fn vorbis_comment(t: &Tags) -> Vec<u8> {
    let mut b = Vec::new();
    let s = |b: &mut Vec<u8>, v: &str| {
        b.extend((v.len() as u32).to_le_bytes());
        b.extend(v.as_bytes());
    };
    s(&mut b, &t.encoder);
    let fields = t.vorbis_fields();
    b.extend((fields.len() as u32).to_le_bytes());
    for (k, v) in fields {
        s(&mut b, &format!("{k}={v}"));
    }
    b
}

/// A FLAC PICTURE block's body (also what Ogg's METADATA_BLOCK_PICTURE carries).
pub(crate) fn picture(c: &crate::metadata::Cover) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend(3u32.to_be_bytes()); // front cover
    b.extend((c.mime.len() as u32).to_be_bytes());
    b.extend(c.mime.as_bytes());
    b.extend(0u32.to_be_bytes()); // no description
    b.extend(c.width.to_be_bytes());
    b.extend(c.height.to_be_bytes());
    b.extend(24u32.to_be_bytes()); // colour depth (informational)
    b.extend(0u32.to_be_bytes()); // not indexed
    b.extend((c.data.len() as u32).to_be_bytes());
    b.extend(&c.data);
    b
}

/// Encodes one or two channels of integer samples (each within `bits`, 16 or 24).
pub fn encode(channels: &[Vec<i32>], sample_rate: u32, bits: u32, tags: &Tags) -> Vec<u8> {
    assert!(bits == 16 || bits == 24, "FLAC is written at 16 or 24 bits");
    assert!(matches!(channels.len(), 1 | 2));
    let n = channels.iter().map(Vec::len).min().unwrap_or(0);
    let mut frames = Vec::new();
    let (mut min_frame, mut max_frame) = (u32::MAX, 0u32);
    for (i, start) in (0..n).step_by(BLOCK).enumerate() {
        let end = (start + BLOCK).min(n);
        let block: Vec<&[i32]> = channels.iter().map(|c| &c[start..end]).collect();
        let frame = encode_frame(i as u64, &block, bits);
        min_frame = min_frame.min(frame.len() as u32);
        max_frame = max_frame.max(frame.len() as u32);
        frames.extend_from_slice(&frame);
    }
    if n == 0 {
        min_frame = 0;
    }

    let mut blocks: Vec<(u64, Vec<u8>)> = vec![(4, vorbis_comment(tags))];
    if let Some(c) = &tags.cover {
        blocks.push((6, picture(c)));
    }
    let mut w = BitWriter::default();
    w.bytes(b"fLaC");
    w.bits(0, 1); // not the last metadata block
    w.bits(0, 7); // STREAMINFO
    w.bits(34, 24);
    let block = BLOCK.min(n.max(16)) as u64;
    w.bits(block, 16);
    w.bits(block, 16);
    w.bits(min_frame as u64, 24);
    w.bits(max_frame as u64, 24);
    w.bits(sample_rate as u64, 20);
    w.bits(channels.len() as u64 - 1, 3);
    w.bits(bits as u64 - 1, 5);
    w.bits(n as u64, 36);
    w.bytes(&audio_md5(channels, n, bits));
    let last = blocks.len() - 1;
    for (i, (kind, body)) in blocks.iter().enumerate() {
        w.bits((i == last) as u64, 1);
        w.bits(*kind, 7);
        w.bits(body.len() as u64, 24);
        w.bytes(body);
    }
    let mut out = w.finish();
    out.extend_from_slice(&frames);
    out
}

/// The MD5 FLAC's STREAMINFO holds: of the interleaved samples, each little-endian in
/// `bits / 8` bytes.
pub fn audio_md5(channels: &[Vec<i32>], n: usize, bits: u32) -> [u8; 16] {
    use md5::{Digest, Md5};
    let bytes = (bits / 8) as usize;
    let mut h = Md5::new();
    let mut buf = Vec::with_capacity(4096 * channels.len() * bytes);
    for start in (0..n).step_by(4096) {
        buf.clear();
        for i in start..(start + 4096).min(n) {
            for c in channels {
                buf.extend_from_slice(&c[i].to_le_bytes()[..bytes]);
            }
        }
        h.update(&buf);
    }
    h.finalize().into()
}

fn encode_frame(number: u64, ch: &[&[i32]], bits: u32) -> Vec<u8> {
    let n = ch[0].len();
    let stereo = ch.len() == 2;
    // Independent stereo, or left plus side (left - right, one bit wider).
    let side: Vec<i32> = if stereo {
        ch[0].iter().zip(ch[1]).map(|(l, r)| l - r).collect()
    } else {
        Vec::new()
    };
    let l = plan(ch[0], bits);
    let (r, s) = if stereo {
        (Some(plan(ch[1], bits)), Some(plan(&side, bits + 1)))
    } else {
        (None, None)
    };
    let left_side = matches!((&r, &s), (Some(r), Some(s)) if s.bits < r.bits);

    let mut w = BitWriter::default();
    w.bits(0b11_1111_1111_1110, 14);
    w.bits(0, 1);
    w.bits(0, 1); // fixed block size
    w.bits(0b0111, 4); // block size - 1 in 16 bits after the header
    w.bits(0b0000, 4); // sample rate from STREAMINFO
    let assignment = match (stereo, left_side) {
        (false, _) => 0b0000,
        (true, false) => 0b0001,
        (true, true) => 0b1000,
    };
    w.bits(assignment, 4);
    w.bits(if bits == 16 { 0b100 } else { 0b110 }, 3);
    w.bits(0, 1);
    for b in utf8_number(number) {
        w.bits(b as u64, 8);
    }
    w.bits(n as u64 - 1, 16);
    let crc = crc8(&w.out);
    w.bits(crc as u64, 8);

    write_subframe(&mut w, ch[0], bits, &l);
    if left_side {
        write_subframe(&mut w, &side, bits + 1, s.as_ref().unwrap());
    } else if let Some(r) = &r {
        write_subframe(&mut w, ch[1], bits, r);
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

    fn decode(bytes: &[u8]) -> (claxon::FlacReader<std::io::Cursor<&[u8]>>, Vec<i32>) {
        let mut r = claxon::FlacReader::new(std::io::Cursor::new(bytes)).unwrap();
        let s = r.samples().collect::<Result<Vec<_>, _>>().unwrap();
        (r, s)
    }

    fn interleave(l: &[i32], r: &[i32]) -> Vec<i32> {
        l.iter().zip(r).flat_map(|(a, b)| [*a, *b]).collect()
    }

    fn tags() -> Tags {
        Tags {
            title: Some("Night Drive".into()),
            artist: Some("Nervess".into()),
            isrc: Some("USS1Z2600001".into()),
            encoder: "test".into(),
            ..Default::default()
        }
    }

    #[test]
    fn round_trips_losslessly_at_16_and_24_bits_in_mono_and_stereo() {
        for bits in [16u32, 24] {
            let full = (1i32 << (bits - 1)) - 1;
            let n = 10_000; // not a multiple of the block size
            let l: Vec<i32> = (0..n)
                .map(|i| ((i as f32 * 0.05).sin() * full as f32 * 0.9) as i32)
                .collect();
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
            let bytes = encode(&[l.clone(), r.clone()], 48_000, bits, &tags());
            let (reader, s) = decode(&bytes);
            let info = reader.streaminfo();
            assert_eq!(info.sample_rate, 48_000);
            assert_eq!(info.bits_per_sample, bits);
            assert_eq!(info.channels, 2);
            assert_eq!(info.samples, Some(n as u64));
            assert_eq!(s, interleave(&l, &r));

            let bytes = encode(std::slice::from_ref(&l), 44_100, bits, &tags());
            let (reader, s) = decode(&bytes);
            assert_eq!(reader.streaminfo().channels, 1);
            assert_eq!(s, l);
        }
    }

    #[test]
    fn tags_are_readable_vorbis_comments() {
        let z = vec![0; 100];
        let mut t = tags();
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(1u32.to_be_bytes());
        png.extend(1u32.to_be_bytes());
        t.cover = Some(crate::metadata::Cover::from_bytes(png.clone()).unwrap());
        let bytes = encode(&[z.clone(), z], 48_000, 16, &t);
        let (r, _) = decode(&bytes);
        assert_eq!(r.get_tag("TITLE").next(), Some("Night Drive"));
        assert_eq!(r.get_tag("ARTIST").next(), Some("Nervess"));
        assert_eq!(r.get_tag("ISRC").next(), Some("USS1Z2600001"));
        assert_eq!(r.vendor(), Some("test"));
        assert!(bytes.windows(png.len()).any(|w| w == png));
    }

    #[test]
    fn streaminfo_carries_the_md5_of_the_samples() {
        // MD5 of no data is the well-known d41d8cd9...
        assert_eq!(
            audio_md5(&[vec![], vec![]], 0, 16)[..4],
            [0xd4, 0x1d, 0x8c, 0xd9]
        );
        let l = vec![1, -2, 300];
        let r = vec![-1, 2, -300];
        let bytes = encode(&[l.clone(), r.clone()], 48_000, 16, &tags());
        let (reader, _) = decode(&bytes);
        let mut raw = Vec::new();
        for i in 0..3 {
            raw.extend((l[i] as i16).to_le_bytes());
            raw.extend((r[i] as i16).to_le_bytes());
        }
        use md5::{Digest, Md5};
        let want: [u8; 16] = Md5::digest(&raw).into();
        assert_eq!(reader.streaminfo().md5sum, want);
    }

    #[test]
    fn silence_compresses() {
        let z = vec![0; 48_000];
        let bytes = encode(&[z.clone(), z], 44_100, 16, &tags());
        assert!(bytes.len() < 2_500, "{} bytes for silence", bytes.len());
    }

    #[test]
    fn frame_numbers_code_like_utf8() {
        assert_eq!(utf8_number(0x7f), vec![0x7f]);
        assert_eq!(utf8_number(0x80), vec![0xc2, 0x80]);
        assert_eq!(utf8_number(0x7ff), vec![0xdf, 0xbf]);
        assert_eq!(utf8_number(0x800), vec![0xe0, 0xa0, 0x80]);
    }
}
