//! Metadata on rendered files: Vorbis comments in FLAC (a VORBIS_COMMENT block after
//! STREAMINFO) and a LIST/INFO chunk in WAV, so a bounce says what it is in any player.

use anyhow::{bail, Result};
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub comment: Option<String>,
    pub bpm: Option<f64>,
    pub track_number: Option<usize>,
}

const SOFTWARE: &str = concat!("nervess-studio ", env!("CARGO_PKG_VERSION"));

impl Tags {
    fn vorbis(&self) -> Vec<(String, String)> {
        let mut v = Vec::new();
        let mut put = |k: &str, val: &Option<String>| {
            if let Some(x) = val.as_ref().filter(|x| !x.is_empty()) {
                v.push((k.to_string(), x.clone()));
            }
        };
        put("TITLE", &self.title);
        put("ARTIST", &self.artist);
        put("ALBUM", &self.album);
        put("COMMENT", &self.comment);
        if let Some(b) = self.bpm {
            v.push(("BPM".into(), format!("{}", (b * 100.0).round() / 100.0)));
        }
        if let Some(n) = self.track_number {
            v.push(("TRACKNUMBER".into(), n.to_string()));
        }
        v
    }
}

/// Adds the tags to a FLAC file this crate wrote (STREAMINFO as its only metadata block).
pub fn tag_flac(path: &Path, tags: &Tags) -> Result<()> {
    let mut b = std::fs::read(path)?;
    if b.len() < 42 || &b[..4] != b"fLaC" || b[4] & 0x7f != 0 || b[4] & 0x80 == 0 {
        bail!("{}: not a FLAC with a lone STREAMINFO", path.display());
    }
    let mut body = Vec::new();
    let le = |v: &mut Vec<u8>, n: usize| v.extend_from_slice(&(n as u32).to_le_bytes());
    le(&mut body, SOFTWARE.len());
    body.extend_from_slice(SOFTWARE.as_bytes());
    let comments = tags.vorbis();
    le(&mut body, comments.len());
    for (k, v) in comments {
        let c = format!("{k}={v}");
        le(&mut body, c.len());
        body.extend_from_slice(c.as_bytes());
    }
    if body.len() >= 1 << 24 {
        bail!("tags too long");
    }
    let mut block = vec![0x80 | 4];
    block.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
    block.extend_from_slice(&body);
    b[4] &= 0x7f; // STREAMINFO is no longer the last block
    b.splice(42..42, block);
    std::fs::write(path, b)?;
    Ok(())
}

/// Appends a LIST/INFO chunk to a WAV file and fixes the RIFF size.
pub fn tag_wav(path: &Path, tags: &Tags) -> Result<()> {
    let mut b = std::fs::read(path)?;
    if b.len() < 12 || &b[..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        bail!("{}: not a WAV file", path.display());
    }
    if b.len() % 2 == 1 {
        b.push(0);
    }
    let mut info = b"INFO".to_vec();
    let mut sub = |id: &[u8; 4], text: &str| {
        let mut t = text.as_bytes().to_vec();
        t.push(0);
        info.extend_from_slice(id);
        info.extend_from_slice(&(t.len() as u32).to_le_bytes());
        info.extend_from_slice(&t);
        if t.len() % 2 == 1 {
            info.push(0);
        }
    };
    let pairs: [(&[u8; 4], &Option<String>); 4] = [
        (b"INAM", &tags.title),
        (b"IART", &tags.artist),
        (b"IPRD", &tags.album),
        (b"ICMT", &tags.comment),
    ];
    for (id, v) in pairs {
        if let Some(v) = v.as_ref().filter(|v| !v.is_empty()) {
            sub(id, v);
        }
    }
    if let Some(n) = tags.track_number {
        sub(b"ITRK", &n.to_string());
    }
    sub(b"ISFT", SOFTWARE);
    b.extend_from_slice(b"LIST");
    b.extend_from_slice(&(info.len() as u32).to_le_bytes());
    b.extend_from_slice(&info);
    let riff = (b.len() - 8) as u32;
    b[4..8].copy_from_slice(&riff.to_le_bytes());
    std::fs::write(path, b)?;
    Ok(())
}

pub fn tag(path: &Path, flac: bool, tags: &Tags) -> Result<()> {
    if flac {
        tag_flac(path, tags)
    } else {
        tag_wav(path, tags)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_engine::Stereo;

    fn tone() -> Stereo {
        let v: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
        Stereo {
            sample_rate: 48_000,
            left: v.clone(),
            right: v,
        }
    }

    fn tags() -> Tags {
        Tags {
            title: Some("Night Drive".into()),
            artist: Some("Nervess".into()),
            bpm: Some(128.0),
            track_number: Some(2),
            ..Default::default()
        }
    }

    #[test]
    fn flac_tags_read_back_and_audio_is_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.flac");
        crate::flac::write(&p, &tone(), 16).unwrap();
        tag_flac(&p, &tags()).unwrap();
        let mut r = claxon::FlacReader::open(&p).unwrap();
        assert_eq!(r.get_tag("TITLE").next(), Some("Night Drive"));
        assert_eq!(r.get_tag("BPM").next(), Some("128"));
        assert_eq!(r.get_tag("TRACKNUMBER").next(), Some("2"));
        assert!(r.vendor().unwrap().starts_with("nervess-studio"));
        assert_eq!(r.samples().count(), 9600);
    }

    #[test]
    fn wav_info_chunk_is_valid_riff() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.wav");
        studio_engine::wav::write(&p, &tone()).unwrap();
        tag_wav(&p, &tags()).unwrap();
        let b = std::fs::read(&p).unwrap();
        let riff = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
        assert_eq!(riff, b.len() - 8);
        let text = String::from_utf8_lossy(&b);
        assert!(text.contains("INAM") && text.contains("Night Drive"));
        let back = studio_engine::wav::read(&p).unwrap();
        assert_eq!(back.len(), 4800);
    }
}
