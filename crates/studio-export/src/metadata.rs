//! Tags written into every format: title, artist, album, ISRC and the rest, plus cover art.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Metadata {
    /// Default: the project's name for the mix, the track's for a stem.
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    /// A year or a full date ("2026", "2026-11-06").
    pub date: Option<String>,
    pub genre: Option<String>,
    pub comment: Option<String>,
    pub composer: Option<String>,
    pub copyright: Option<String>,
    /// International Standard Recording Code: "CC-XXX-YY-NNNNN" or the 12 characters bare.
    pub isrc: Option<String>,
    pub track_number: Option<u32>,
    /// A PNG or JPEG file.
    pub cover: Option<PathBuf>,
}

/// Cover art read from its file.
#[derive(Debug, Clone, PartialEq)]
pub struct Cover {
    pub mime: &'static str,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl Cover {
    /// Recognises a PNG or JPEG by its signature, and reads its size.
    pub fn from_bytes(data: Vec<u8>) -> Result<Self, String> {
        if data.starts_with(b"\x89PNG\r\n\x1a\n") && data.len() >= 24 {
            let be =
                |i: usize| u32::from_be_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
            let (width, height) = (be(16), be(20));
            return Ok(Self {
                mime: "image/png",
                width,
                height,
                data,
            });
        }
        if data.starts_with(&[0xff, 0xd8]) {
            let (width, height) = jpeg_size(&data).unwrap_or((0, 0));
            return Ok(Self {
                mime: "image/jpeg",
                width,
                height,
                data,
            });
        }
        Err("cover art must be a PNG or JPEG".into())
    }
}

/// The frame size from a JPEG's first start-of-frame marker.
fn jpeg_size(d: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2;
    while i + 9 < d.len() {
        if d[i] != 0xff {
            return None;
        }
        let marker = d[i + 1];
        let len = u16::from_be_bytes([d[i + 2], d[i + 3]]) as usize;
        if matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let h = u16::from_be_bytes([d[i + 5], d[i + 6]]) as u32;
            let w = u16::from_be_bytes([d[i + 7], d[i + 8]]) as u32;
            return Some((w, h));
        }
        i += 2 + len;
    }
    None
}

/// The tags of one file, resolved: the title filled in, the ISRC checked, the cover read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub date: Option<String>,
    pub genre: Option<String>,
    pub comment: Option<String>,
    pub composer: Option<String>,
    pub copyright: Option<String>,
    pub isrc: Option<String>,
    pub track_number: Option<u32>,
    pub cover: Option<Cover>,
    /// The software that wrote the file.
    pub encoder: String,
}

/// An ISRC without its hyphens, upper case, if it has the right shape: a two-letter country,
/// three alphanumerics, a two-digit year and a five-digit number.
pub fn normalize_isrc(s: &str) -> Option<String> {
    let bare: String = s
        .chars()
        .filter(|c| !matches!(c, '-' | ' '))
        .collect::<String>()
        .to_ascii_uppercase();
    let b = bare.as_bytes();
    let ok = b.len() == 12
        && b[..2].iter().all(u8::is_ascii_alphabetic)
        && b[2..5].iter().all(u8::is_ascii_alphanumeric)
        && b[5..].iter().all(u8::is_ascii_digit);
    ok.then_some(bare)
}

impl Tags {
    /// Resolves `meta` for a file titled `default_title` by default.
    pub fn resolve(meta: &Metadata, default_title: &str) -> Result<Self, String> {
        let clean = |s: &Option<String>| {
            s.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
        };
        let isrc = match clean(&meta.isrc) {
            Some(s) => Some(normalize_isrc(&s).ok_or_else(|| {
                format!("{s:?} is not an ISRC (two letters, three letters or digits, then seven digits)")
            })?),
            None => None,
        };
        let cover = match &meta.cover {
            Some(path) => {
                let data = std::fs::read(path)
                    .map_err(|e| format!("cover art {}: {e}", path.display()))?;
                Some(Cover::from_bytes(data)?)
            }
            None => None,
        };
        Ok(Self {
            title: clean(&meta.title).or_else(|| clean(&Some(default_title.to_string()))),
            artist: clean(&meta.artist),
            album: clean(&meta.album),
            album_artist: clean(&meta.album_artist),
            date: clean(&meta.date),
            genre: clean(&meta.genre),
            comment: clean(&meta.comment),
            composer: clean(&meta.composer),
            copyright: clean(&meta.copyright),
            isrc,
            track_number: meta.track_number,
            cover,
            encoder: format!("nervess-studio {}", env!("CARGO_PKG_VERSION")),
        })
    }

    /// The text tags as Vorbis comment fields (FLAC, Ogg): `(FIELD, value)`.
    pub fn vorbis_fields(&self) -> Vec<(&'static str, String)> {
        let mut out = Vec::new();
        let mut put = |k: &'static str, v: &Option<String>| {
            if let Some(v) = v {
                out.push((k, v.clone()));
            }
        };
        put("TITLE", &self.title);
        put("ARTIST", &self.artist);
        put("ALBUM", &self.album);
        put("ALBUMARTIST", &self.album_artist);
        put("DATE", &self.date);
        put("GENRE", &self.genre);
        put("COMMENT", &self.comment);
        put("COMPOSER", &self.composer);
        put("COPYRIGHT", &self.copyright);
        put("ISRC", &self.isrc);
        put("TRACKNUMBER", &self.track_number.map(|n| n.to_string()));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isrc_is_checked_and_normalised() {
        assert_eq!(
            normalize_isrc("us-s1z-26-00001").as_deref(),
            Some("USS1Z2600001")
        );
        assert_eq!(
            normalize_isrc("USS1Z2600001").as_deref(),
            Some("USS1Z2600001")
        );
        assert_eq!(normalize_isrc("US-S1Z-26-0001"), None);
        assert_eq!(normalize_isrc("1SS1Z2600001"), None);
        let bad = Metadata {
            isrc: Some("nope".into()),
            ..Default::default()
        };
        assert!(Tags::resolve(&bad, "x").is_err());
    }

    #[test]
    fn the_title_defaults_and_blank_fields_drop() {
        let m = Metadata {
            artist: Some("  ".into()),
            album: Some(" Night ".into()),
            ..Default::default()
        };
        let t = Tags::resolve(&m, "Song").unwrap();
        assert_eq!(t.title.as_deref(), Some("Song"));
        assert_eq!(t.artist, None);
        assert_eq!(t.album.as_deref(), Some("Night"));
    }

    #[test]
    fn covers_are_recognised_with_their_size() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(300u32.to_be_bytes());
        png.extend(200u32.to_be_bytes());
        let c = Cover::from_bytes(png).unwrap();
        assert_eq!((c.mime, c.width, c.height), ("image/png", 300, 200));
        let jpeg = vec![
            0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 11, 8, 0, 50, 0, 80, 3, 0, 0, 0,
        ];
        let c = Cover::from_bytes(jpeg).unwrap();
        assert_eq!((c.mime, c.width, c.height), ("image/jpeg", 80, 50));
        assert!(Cover::from_bytes(b"GIF89a".to_vec()).is_err());
    }
}
