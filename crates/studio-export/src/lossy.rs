//! Lossy formats: MP3 (LAME, constant bit rate, joint stereo, highest quality, with an ID3v2.3
//! tag in front), Ogg Vorbis (libvorbis aoTuV, average bit rate) and Ogg Opus (libopus, 20 ms
//! frames at 48 kHz, constrained VBR). The encoders are built from bundled C sources.
//!
//! Each takes levelled float channels (no dither: the encoders quantise themselves). Lossy
//! coding can raise the true peak by a dB or so, so aim the ceiling at -1 dBTP or lower.

use crate::metadata::Tags;
use std::num::{NonZeroU32, NonZeroU8};

/// The bit rates offered, and the default, per format.
pub const MP3_KBPS: &[u32] = &[128, 160, 192, 224, 256, 320];
pub const MP3_DEFAULT_KBPS: u32 = 320;
pub const VORBIS_KBPS: &[u32] = &[96, 128, 160, 192, 256, 320];
pub const VORBIS_DEFAULT_KBPS: u32 = 192;
pub const OPUS_KBPS: &[u32] = &[64, 96, 128, 160, 192, 256];
pub const OPUS_DEFAULT_KBPS: u32 = 160;

/// The sample rates MP3 can be written at (MPEG-1 and MPEG-2).
pub const MP3_RATES: &[u32] = &[
    8_000, 11_025, 12_000, 16_000, 22_050, 24_000, 32_000, 44_100, 48_000,
];

/// Opus always codes at 48 kHz.
pub const OPUS_RATE: u32 = 48_000;

pub fn mp3(ch: &[Vec<f32>], sample_rate: u32, kbps: u32, tags: &Tags) -> Result<Vec<u8>, String> {
    use mp3lame_encoder::{Bitrate, Builder, DualPcm, FlushNoGap, Mode, MonoPcm, Quality};
    let brate = match kbps {
        128 => Bitrate::Kbps128,
        160 => Bitrate::Kbps160,
        192 => Bitrate::Kbps192,
        224 => Bitrate::Kbps224,
        256 => Bitrate::Kbps256,
        320 => Bitrate::Kbps320,
        _ => return Err(format!("MP3 is written at {MP3_KBPS:?} kbps, not {kbps}")),
    };
    let err = |e: mp3lame_encoder::BuildError| format!("MP3 encoder: {e:?}");
    let mut b = Builder::new().ok_or("MP3 encoder: out of memory")?;
    b.set_num_channels(ch.len() as u8).map_err(err)?;
    b.set_sample_rate(sample_rate).map_err(err)?;
    b.set_brate(brate).map_err(err)?;
    b.set_mode(if ch.len() == 1 {
        Mode::Mono
    } else {
        Mode::JointStereo
    })
    .map_err(err)?;
    b.set_quality(Quality::Best).map_err(err)?;
    b.set_to_write_vbr_tag(false).map_err(err)?;
    let mut enc = b.build().map_err(err)?;
    let mut out = crate::id3::tag(tags);
    let n = ch[0].len();
    let step = 1152 * 32;
    let enc_err = |e: mp3lame_encoder::EncodeError| format!("MP3 encoder: {e:?}");
    for start in (0..n).step_by(step) {
        let end = (start + step).min(n);
        out.reserve(mp3lame_encoder::max_required_buffer_size(end - start));
        if ch.len() == 1 {
            enc.encode_to_vec(MonoPcm(&ch[0][start..end]), &mut out)
        } else {
            let pcm = DualPcm {
                left: &ch[0][start..end],
                right: &ch[1][start..end],
            };
            enc.encode_to_vec(pcm, &mut out)
        }
        .map_err(enc_err)?;
    }
    out.reserve(7_200);
    enc.flush_to_vec::<FlushNoGap>(&mut out).map_err(enc_err)?;
    Ok(out)
}

pub fn vorbis(
    ch: &[Vec<f32>],
    sample_rate: u32,
    kbps: u32,
    tags: &Tags,
) -> Result<Vec<u8>, String> {
    use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoderBuilder};
    let err = |e: vorbis_rs::VorbisError| format!("Vorbis encoder: {e}");
    let rate = NonZeroU32::new(sample_rate).ok_or("no sample rate")?;
    let channels = NonZeroU8::new(ch.len() as u8).ok_or("no channels")?;
    let target = NonZeroU32::new(kbps * 1000).ok_or("no bit rate")?;
    // A fixed serial, so the same audio makes the same file.
    let mut b = VorbisEncoderBuilder::new_with_serial(rate, channels, Vec::new(), 0x6e65_7276);
    b.bitrate_management_strategy(VorbisBitrateManagementStrategy::Abr {
        average_bitrate: target,
    });
    let mut fields: Vec<(String, String)> = tags
        .vorbis_fields()
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    if let Some(c) = &tags.cover {
        fields.push((
            "METADATA_BLOCK_PICTURE".into(),
            base64(&crate::flac::picture(c)),
        ));
    }
    b.comment_tags(fields).map_err(err)?;
    let mut enc = b.build().map_err(err)?;
    let n = ch[0].len();
    for start in (0..n).step_by(1024) {
        let end = (start + 1024).min(n);
        let block: Vec<&[f32]> = ch.iter().map(|c| &c[start..end]).collect();
        enc.encode_audio_block(&block).map_err(err)?;
    }
    enc.finish().map_err(err)
}

/// Ogg Opus at 48 kHz; `input_rate` is recorded as the original rate.
pub fn opus(ch: &[Vec<f32>], input_rate: u32, kbps: u32, tags: &Tags) -> Result<Vec<u8>, String> {
    use ogg::writing::{PacketWriteEndInfo, PacketWriter};
    let err = |e: opus::Error| format!("Opus encoder: {e}");
    let channels = match ch.len() {
        1 => opus::Channels::Mono,
        _ => opus::Channels::Stereo,
    };
    let mut enc = opus::Encoder::new(OPUS_RATE, channels, opus::Application::Audio).map_err(err)?;
    enc.set_bitrate(opus::Bitrate::Bits(kbps as i32 * 1000))
        .map_err(err)?;
    enc.set_vbr(true).map_err(err)?;
    enc.set_vbr_constraint(true).map_err(err)?;
    let pre_skip = enc.get_lookahead().map_err(err)?.max(0) as u64;

    const FRAME: usize = 960;
    let serial = 0x6f70_7573;
    let mut w = PacketWriter::new(Vec::new());
    let io = |e: std::io::Error| format!("Ogg: {e}");

    let mut head = b"OpusHead".to_vec();
    head.push(1);
    head.push(ch.len() as u8);
    head.extend((pre_skip as u16).to_le_bytes());
    head.extend(input_rate.to_le_bytes());
    head.extend(0i16.to_le_bytes());
    head.push(0);
    w.write_packet(head, serial, PacketWriteEndInfo::EndPage, 0)
        .map_err(io)?;

    let mut comments: Vec<String> = tags
        .vorbis_fields()
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    if let Some(c) = &tags.cover {
        comments.push(format!(
            "METADATA_BLOCK_PICTURE={}",
            base64(&crate::flac::picture(c))
        ));
    }
    let mut opus_tags = b"OpusTags".to_vec();
    opus_tags.extend((tags.encoder.len() as u32).to_le_bytes());
    opus_tags.extend(tags.encoder.as_bytes());
    opus_tags.extend((comments.len() as u32).to_le_bytes());
    for c in &comments {
        opus_tags.extend((c.len() as u32).to_le_bytes());
        opus_tags.extend(c.as_bytes());
    }
    w.write_packet(opus_tags, serial, PacketWriteEndInfo::EndPage, 0)
        .map_err(io)?;

    let n = ch[0].len();
    // The decoder drops the first `pre_skip` samples, so code that much more at the end.
    let frames = (n + pre_skip as usize).div_ceil(FRAME).max(1);
    let nch = ch.len();
    let mut pcm = vec![0f32; FRAME * nch];
    let mut packet = vec![0u8; 4000];
    for f in 0..frames {
        pcm.fill(0.0);
        for i in 0..FRAME {
            let at = f * FRAME + i;
            if at < n {
                for (c, chan) in ch.iter().enumerate() {
                    pcm[i * nch + c] = chan[at];
                }
            }
        }
        let len = enc.encode_float(&pcm, &mut packet).map_err(err)?;
        let last = f + 1 == frames;
        // The last packet's granule position trims the padding: pre-skip plus the real length.
        let granule = if last {
            pre_skip + n as u64
        } else {
            pre_skip + ((f + 1) * FRAME) as u64
        };
        let end = if last {
            PacketWriteEndInfo::EndStream
        } else {
            PacketWriteEndInfo::NormalPacket
        };
        w.write_packet(packet[..len].to_vec(), serial, end, granule)
            .map_err(io)?;
    }
    Ok(w.into_inner())
}

/// Standard base64 with padding (for METADATA_BLOCK_PICTURE).
pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let v = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                s.push(T[(v >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn tone(sr: u32, seconds: f64, freq: f64) -> Vec<Vec<f32>> {
        let x: Vec<f32> = (0..(sr as f64 * seconds) as usize)
            .map(|i| (0.5 * (TAU * freq * i as f64 / sr as f64).sin()) as f32)
            .collect();
        vec![x.clone(), x]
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

    /// The level of `freq` in `x`, by a single-bin DFT over the middle half.
    fn level(x: &[f32], sr: u32, freq: f64) -> f64 {
        let mid = &x[x.len() / 4..x.len() * 3 / 4];
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &v) in mid.iter().enumerate() {
            let w = TAU * freq * i as f64 / sr as f64;
            re += v as f64 * w.cos();
            im += v as f64 * w.sin();
        }
        2.0 * (re * re + im * im).sqrt() / mid.len() as f64
    }

    #[test]
    fn base64_matches_the_rfc_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn mp3_decodes_to_the_tone_at_the_bit_rate() {
        use symphonia::core::codecs::DecoderOptions;
        use symphonia::core::formats::FormatOptions;
        use symphonia::core::io::MediaSourceStream;
        use symphonia::core::meta::MetadataOptions;
        use symphonia::core::probe::Hint;
        let a = tone(44_100, 2.0, 1_000.0);
        let b = mp3(&a, 44_100, 192, &tags()).unwrap();
        assert!(b.starts_with(b"ID3\x03"));
        // 192 kbps for 2 s, plus the tag: about 48 kB.
        assert!((40_000..60_000).contains(&b.len()), "{}", b.len());
        let mss = MediaSourceStream::new(Box::new(std::io::Cursor::new(b)), Default::default());
        let mut hint = Hint::new();
        hint.with_extension("mp3");
        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                mss,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )
            .unwrap();
        let mut format = probed.format;
        let track = format.default_track().unwrap().clone();
        let mut dec = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .unwrap();
        let mut left = Vec::new();
        while let Ok(packet) = format.next_packet() {
            let buf = dec.decode(&packet).unwrap();
            let mut s = symphonia::core::audio::SampleBuffer::<f32>::new(
                buf.capacity() as u64,
                *buf.spec(),
            );
            s.copy_interleaved_ref(buf);
            left.extend(s.samples().iter().step_by(2));
        }
        // LAME's delay and padding are not trimmed without a LAME tag: about 2 s either way.
        assert!((86_000..92_000).contains(&left.len()), "{}", left.len());
        let l = level(&left, 44_100, 1_000.0);
        assert!((l - 0.5).abs() < 0.03, "{l}");
        assert!(MP3_RATES.contains(&44_100) && mp3(&a, 44_100, 100, &tags()).is_err());
    }

    #[test]
    fn vorbis_decodes_to_the_tone_with_its_tags() {
        let a = tone(48_000, 2.0, 1_000.0);
        let b = vorbis(&a, 48_000, 160, &tags()).unwrap();
        assert!(b.starts_with(b"OggS"));
        assert!(b.windows(12).any(|w| w == b"ARTIST=Nerve"));
        let mut d = vorbis_rs::VorbisDecoder::new(std::io::Cursor::new(b)).unwrap();
        assert_eq!(d.sampling_frequency().get(), 48_000);
        let mut left = Vec::new();
        while let Some(block) = d.decode_audio_block().unwrap() {
            left.extend_from_slice(block.samples()[0]);
        }
        assert_eq!(left.len(), 96_000);
        let l = level(&left, 48_000, 1_000.0);
        assert!((l - 0.5).abs() < 0.03, "{l}");
    }

    #[test]
    fn opus_is_valid_ogg_with_trimmed_length_and_decodes_to_the_tone() {
        let a = tone(48_000, 1.0, 1_000.0);
        let b = opus(&a, 44_100, 128, &tags()).unwrap();
        let mut r = ogg::reading::PacketReader::new(std::io::Cursor::new(b));
        let head = r.read_packet().unwrap().unwrap();
        assert_eq!(&head.data[..8], b"OpusHead");
        assert_eq!(head.data[9], 2);
        let pre_skip = u16::from_le_bytes([head.data[10], head.data[11]]) as usize;
        assert_eq!(
            u32::from_le_bytes(head.data[12..16].try_into().unwrap()),
            44_100
        );
        let tags_packet = r.read_packet().unwrap().unwrap();
        assert_eq!(&tags_packet.data[..8], b"OpusTags");
        let mut dec = opus::Decoder::new(48_000, opus::Channels::Stereo).unwrap();
        let mut pcm = Vec::new();
        let mut last_granule = 0;
        let mut buf = vec![0f32; 5760 * 2];
        while let Some(p) = r.read_packet().unwrap() {
            let n = dec.decode_float(&p.data, &mut buf, false).unwrap();
            pcm.extend(buf[..n * 2].iter().step_by(2));
            last_granule = p.absgp_page();
        }
        assert_eq!(last_granule as usize, pre_skip + 48_000);
        let left = &pcm[pre_skip..pre_skip + 48_000];
        let l = level(left, 48_000, 1_000.0);
        assert!((l - 0.5).abs() < 0.03, "{l}");
    }
}
