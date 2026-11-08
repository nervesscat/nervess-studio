//! ID3v2.3 tags: the `id3 ` chunk of a WAV file (and the head of an MP3).

use crate::metadata::Tags;

/// A text frame, UTF-16 with a byte-order mark (ID3v2.3 has no UTF-8).
fn text_frame(out: &mut Vec<u8>, id: &[u8; 4], value: &str) {
    let mut body = vec![1u8, 0xff, 0xfe];
    for u in value.encode_utf16() {
        body.extend(u.to_le_bytes());
    }
    frame(out, id, &body);
}

fn frame(out: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
    out.extend(id);
    out.extend((body.len() as u32).to_be_bytes());
    out.extend([0, 0]);
    out.extend(body);
}

/// A syncsafe 28-bit integer: seven bits per byte.
fn syncsafe(n: u32) -> [u8; 4] {
    [
        (n >> 21 & 0x7f) as u8,
        (n >> 14 & 0x7f) as u8,
        (n >> 7 & 0x7f) as u8,
        (n & 0x7f) as u8,
    ]
}

/// The whole tag: header and frames.
pub fn tag(t: &Tags) -> Vec<u8> {
    let mut f = Vec::new();
    let texts: [(&[u8; 4], Option<String>); 11] = [
        (b"TIT2", t.title.clone()),
        (b"TPE1", t.artist.clone()),
        (b"TALB", t.album.clone()),
        (b"TPE2", t.album_artist.clone()),
        (
            b"TYER",
            t.date.as_ref().map(|d| d.chars().take(4).collect()),
        ),
        (b"TCON", t.genre.clone()),
        (b"TCOM", t.composer.clone()),
        (b"TCOP", t.copyright.clone()),
        (b"TSRC", t.isrc.clone()),
        (b"TRCK", t.track_number.map(|n| n.to_string())),
        (b"TSSE", Some(t.encoder.clone())),
    ];
    for (id, v) in texts {
        if let Some(v) = v {
            text_frame(&mut f, id, &v);
        }
    }
    if let Some(c) = &t.comment {
        // Encoding, language, an empty description, the text.
        let mut body = vec![1u8];
        body.extend(b"eng");
        body.extend([0xff, 0xfe, 0, 0, 0xff, 0xfe]);
        for u in c.encode_utf16() {
            body.extend(u.to_le_bytes());
        }
        frame(&mut f, b"COMM", &body);
    }
    if let Some(c) = &t.cover {
        // Latin-1 encoding, the MIME type, picture type 3 (front cover), no description.
        let mut body = vec![0u8];
        body.extend(c.mime.as_bytes());
        body.extend([0, 3, 0]);
        body.extend(&c.data);
        frame(&mut f, b"APIC", &body);
    }
    let mut out = b"ID3\x03\x00\x00".to_vec();
    out.extend(syncsafe(f.len() as u32));
    out.extend(f);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_have_a_valid_header_and_frames() {
        let t = Tags {
            title: Some("Nuit".into()),
            isrc: Some("USS1Z2600001".into()),
            encoder: "test".into(),
            ..Default::default()
        };
        let b = tag(&t);
        assert_eq!(&b[..5], b"ID3\x03\x00");
        let size = b[6..10].iter().fold(0u32, |a, &x| (a << 7) | x as u32);
        assert_eq!(size as usize, b.len() - 10);
        assert_eq!(&b[10..14], b"TIT2");
        // "Nuit" in UTF-16LE after the BOM.
        assert_eq!(&b[20..23], &[1, 0xff, 0xfe]);
        assert_eq!(&b[23..31], &[b'N', 0, b'u', 0, b'i', 0, b't', 0]);
        assert!(b.windows(4).any(|w| w == b"TSRC"));
        assert_eq!(syncsafe(0x0fff_ffff), [0x7f; 4]);
    }
}
