//! WAV files: 16/24-bit PCM or 32-bit float, mono or stereo, with a `LIST INFO` chunk of tags
//! (read by most players) and an `id3 ` chunk carrying them again with the cover art.

use crate::id3;
use crate::metadata::Tags;

/// A WAV file's RIFF sizes are 32-bit.
pub const MAX_DATA_BYTES: u64 = u32::MAX as u64 - 1_000_000;

pub enum Samples<'a> {
    /// Integers of `bits` (16 or 24), one vector per channel.
    Int {
        bits: u16,
        channels: &'a [Vec<i32>],
    },
    Float(&'a [Vec<f32>]),
}

fn chunk(out: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
    out.extend(id);
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
}

fn info_chunk(t: &Tags) -> Vec<u8> {
    let mut body = b"INFO".to_vec();
    let fields: [(&[u8; 4], Option<String>); 10] = [
        (b"INAM", t.title.clone()),
        (b"IART", t.artist.clone()),
        (b"IPRD", t.album.clone()),
        (b"ICRD", t.date.clone()),
        (b"IGNR", t.genre.clone()),
        (b"ICMT", t.comment.clone()),
        (b"ICOP", t.copyright.clone()),
        (b"ISRC", t.isrc.clone()),
        (b"ITRK", t.track_number.map(|n| n.to_string())),
        (b"ISFT", Some(t.encoder.clone())),
    ];
    for (id, v) in fields {
        if let Some(v) = v {
            let mut s = v.into_bytes();
            s.push(0);
            chunk(&mut body, id, &s);
        }
    }
    body
}

/// The whole file.
pub fn encode(samples: &Samples, sample_rate: u32, tags: &Tags) -> Result<Vec<u8>, String> {
    let (format, bits, channels, frames) = match samples {
        Samples::Int { bits, channels } => (1u16, *bits, channels.len(), channels[0].len()),
        Samples::Float(ch) => (3u16, 32, ch.len(), ch[0].len()),
    };
    let block = channels as u16 * bits / 8;
    let data_len = frames as u64 * block as u64;
    if data_len > MAX_DATA_BYTES {
        return Err("too long for a WAV file (4 GB); export FLAC or a lower rate".into());
    }
    let mut fmt = Vec::with_capacity(18);
    fmt.extend(format.to_le_bytes());
    fmt.extend((channels as u16).to_le_bytes());
    fmt.extend(sample_rate.to_le_bytes());
    fmt.extend((sample_rate * block as u32).to_le_bytes());
    fmt.extend(block.to_le_bytes());
    fmt.extend(bits.to_le_bytes());
    if format == 3 {
        fmt.extend(0u16.to_le_bytes());
    }

    let mut data = Vec::with_capacity(data_len as usize);
    match samples {
        Samples::Int { bits: 16, channels } => {
            for i in 0..frames {
                for ch in channels.iter() {
                    data.extend((ch[i] as i16).to_le_bytes());
                }
            }
        }
        Samples::Int { channels, .. } => {
            for i in 0..frames {
                for ch in channels.iter() {
                    data.extend(&ch[i].to_le_bytes()[..3]);
                }
            }
        }
        Samples::Float(chs) => {
            for i in 0..frames {
                for ch in chs.iter() {
                    data.extend(ch[i].to_le_bytes());
                }
            }
        }
    }

    let mut body = b"WAVE".to_vec();
    chunk(&mut body, b"fmt ", &fmt);
    if format == 3 {
        chunk(&mut body, b"fact", &(frames as u32).to_le_bytes());
    }
    chunk(&mut body, b"LIST", &info_chunk(tags));
    chunk(&mut body, b"data", &data);
    chunk(&mut body, b"id3 ", &id3::tag(tags));
    let mut out = Vec::with_capacity(body.len() + 8);
    chunk(&mut out, b"RIFF", &body);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn hound_reads_every_depth_back() {
        let ints = vec![vec![0, 1000, -1000, 32_767], vec![5, -5, -32_768, 7]];
        let b = encode(
            &Samples::Int {
                bits: 16,
                channels: &ints,
            },
            44_100,
            &tags(),
        )
        .unwrap();
        let mut r = hound::WavReader::new(std::io::Cursor::new(&b)).unwrap();
        assert_eq!(r.spec().sample_rate, 44_100);
        assert_eq!(r.spec().channels, 2);
        let s: Vec<i32> = r.samples::<i32>().map(|s| s.unwrap()).collect();
        assert_eq!(s, vec![0, 5, 1000, -5, -1000, -32_768, 32_767, 7]);

        let ints = vec![vec![8_388_607, -8_388_608, 12_345]];
        let b = encode(
            &Samples::Int {
                bits: 24,
                channels: &ints,
            },
            48_000,
            &tags(),
        )
        .unwrap();
        let mut r = hound::WavReader::new(std::io::Cursor::new(&b)).unwrap();
        assert_eq!((r.spec().bits_per_sample, r.spec().channels), (24, 1));
        let s: Vec<i32> = r.samples::<i32>().map(|s| s.unwrap()).collect();
        assert_eq!(s, ints[0]);

        let f = vec![vec![0.5f32, -0.25], vec![1.5, 0.0]];
        let b = encode(&Samples::Float(&f), 96_000, &tags()).unwrap();
        let mut r = hound::WavReader::new(std::io::Cursor::new(&b)).unwrap();
        let s: Vec<f32> = r.samples::<f32>().map(|s| s.unwrap()).collect();
        assert_eq!(s, vec![0.5, 1.5, -0.25, 0.0]);
    }

    #[test]
    fn tags_land_in_info_and_id3_chunks() {
        let ints = vec![vec![0; 3]; 2];
        let b = encode(
            &Samples::Int {
                bits: 16,
                channels: &ints,
            },
            48_000,
            &tags(),
        )
        .unwrap();
        let has = |needle: &[u8]| b.windows(needle.len()).any(|w| w == needle);
        assert!(has(b"INFOINAM"));
        assert!(has(b"Night Drive\0"));
        assert!(has(b"ISRC\x0d\0\0\0USS1Z2600001\0"));
        assert!(has(b"id3 "));
        assert!(has(b"ID3\x03"));
        let riff = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize;
        assert_eq!(riff + 8, b.len());
    }
}
