//! Unpacking a downloaded archive into a fresh folder, safely.
//!
//! Nothing here ever runs anything. A member is written only if its path stays inside the
//! destination (no absolute paths, no `..`, no drive prefixes, no backslashes), it is a plain
//! file or folder (links, devices and the like refuse the whole archive), and its type is inert:
//! audio, SoundFonts, SFZ, text, licence and image files. Anything else is skipped. The number
//! of members and the total size are capped (zip bombs).

use crate::model::Archive;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

/// Most members unpacked from one archive.
pub const MAX_MEMBERS: usize = 20_000;
/// Most bytes unpacked from one archive.
pub const MAX_UNPACKED: u64 = 6 << 30;

/// What unpacking did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub files: usize,
    pub bytes: u64,
    /// Members left out because their type is not an inert one.
    pub skipped: usize,
}

const INERT: &[&str] = &[
    "sf2", "sfz", "wav", "flac", "ogg", "aif", "aiff", "mp3", "txt", "md", "pdf", "json", "html",
    "htm", "png", "jpg", "jpeg", "xml", "cfg", "ini", "csv", "rtf", "def", "pls",
];
const INERT_NAMES: &[&str] = &[
    "license",
    "licence",
    "readme",
    "copying",
    "notice",
    "authors",
    "credits",
    "changelog",
];

/// Whether a member of this name is kept.
pub fn inert(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => INERT.contains(&ext),
        _ => INERT_NAMES
            .iter()
            .any(|n| name == *n || name.starts_with(&format!("{n}."))),
    }
}

/// A member's path inside `dest`, or why it is refused.
pub fn safe_join(dest: &Path, member: &str) -> Result<PathBuf, String> {
    if member.contains('\\') || member.contains('\0') {
        return Err(format!("`{member}`: a backslash or NUL in a path"));
    }
    let mut out = dest.to_path_buf();
    for c in Path::new(member).components() {
        match c {
            Component::Normal(n) => out.push(n),
            Component::CurDir => {}
            _ => return Err(format!("`{member}` leaves the folder it is unpacked into")),
        }
    }
    Ok(out)
}

/// A reader that fails past `limit` bytes.
struct Limited<R> {
    inner: R,
    left: u64,
}

impl<R: Read> Read for Limited<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n as u64 > self.left {
            return Err(io::Error::other("the archive unpacks to more than allowed"));
        }
        self.left -= n as u64;
        Ok(n)
    }
}

fn write_member(
    dest: &Path,
    member: &str,
    src: &mut dyn Read,
    stats: &mut Stats,
    dirs_only: bool,
) -> Result<(), String> {
    let path = safe_join(dest, member)?;
    if dirs_only {
        return fs::create_dir_all(&path).map_err(|e| e.to_string());
    }
    if !inert(&path) {
        stats.skipped += 1;
        return Ok(());
    }
    if stats.files >= MAX_MEMBERS {
        return Err(format!("more than {MAX_MEMBERS} files in the archive"));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut out = File::create(&path).map_err(|e| e.to_string())?;
    let mut lim = Limited {
        inner: src,
        left: MAX_UNPACKED.saturating_sub(stats.bytes),
    };
    let n = io::copy(&mut lim, &mut out).map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())?;
    stats.files += 1;
    stats.bytes += n;
    Ok(())
}

/// Unpacks `archive` (a file on disk) of the given kind into `dest` (created).
pub fn extract(archive: &Path, kind: Archive, dest: &Path) -> Result<Stats, String> {
    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let mut stats = Stats::default();
    match kind {
        Archive::None => return Err("not an archive".into()),
        Archive::Zip => extract_zip(archive, dest, &mut stats)?,
        Archive::Tar => extract_tar(
            File::open(archive).map_err(|e| e.to_string())?,
            dest,
            &mut stats,
        )?,
        Archive::TarGz => extract_tar(
            flate2::read::GzDecoder::new(File::open(archive).map_err(|e| e.to_string())?),
            dest,
            &mut stats,
        )?,
        Archive::TarXz => {
            // lzma-rs decodes whole streams: into a bounded temp file, then as a tar.
            let tmp = dest.with_extension("xz.tar");
            let r = (|| -> Result<(), String> {
                let mut input = io::BufReader::new(File::open(archive).map_err(|e| e.to_string())?);
                let out = File::create(&tmp).map_err(|e| e.to_string())?;
                let mut out = LimitedWrite {
                    inner: out,
                    left: MAX_UNPACKED,
                };
                lzma_rs::xz_decompress(&mut input, &mut out).map_err(|e| format!("xz: {e}"))?;
                out.inner.flush().map_err(|e| e.to_string())?;
                extract_tar(
                    File::open(&tmp).map_err(|e| e.to_string())?,
                    dest,
                    &mut stats,
                )
            })();
            let _ = fs::remove_file(&tmp);
            r?;
        }
    }
    Ok(stats)
}

struct LimitedWrite<W> {
    inner: W,
    left: u64,
}

impl<W: Write> Write for LimitedWrite<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() as u64 > self.left {
            return Err(io::Error::other("the archive unpacks to more than allowed"));
        }
        self.left -= buf.len() as u64;
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn extract_zip(archive: &Path, dest: &Path, stats: &mut Stats) -> Result<(), String> {
    let mut z = zip::ZipArchive::new(File::open(archive).map_err(|e| e.to_string())?)
        .map_err(|e| format!("zip: {e}"))?;
    if z.len() > MAX_MEMBERS * 2 {
        return Err("too many members in the archive".into());
    }
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| format!("zip: {e}"))?;
        let name = String::from_utf8_lossy(f.name_raw()).into_owned();
        // Symlinks are stored as a unix mode; refuse them.
        if let Some(mode) = f.unix_mode() {
            let kind = mode & 0o170000;
            if kind != 0 && kind != 0o100000 && kind != 0o040000 {
                return Err(format!("`{name}` is not a plain file"));
            }
        }
        let is_dir = f.is_dir();
        write_member(dest, &name, &mut f, stats, is_dir)?;
    }
    Ok(())
}

fn extract_tar<R: Read>(r: R, dest: &Path, stats: &mut Stats) -> Result<(), String> {
    let mut ar = tar::Archive::new(r);
    let entries = ar.entries().map_err(|e| format!("tar: {e}"))?;
    let mut seen = 0usize;
    for e in entries {
        let mut e = e.map_err(|e| format!("tar: {e}"))?;
        seen += 1;
        if seen > MAX_MEMBERS * 2 {
            return Err("too many members in the archive".into());
        }
        let name = e
            .path()
            .map_err(|e| format!("tar: {e}"))?
            .to_string_lossy()
            .into_owned();
        use tar::EntryType as T;
        match e.header().entry_type() {
            T::Regular | T::Continuous => write_member(dest, &name, &mut e, stats, false)?,
            T::Directory => write_member(dest, &name, &mut io::empty(), stats, true)?,
            // Extended headers carry metadata for the next member, not data.
            T::XHeader | T::XGlobalHeader | T::GNULongName | T::GNULongLink => {}
            other => {
                return Err(format!("`{name}` is not a plain file ({other:?})"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sb-archive-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn zip_with(path: &Path, files: &[(&str, &[u8])]) {
        let mut z = zip::ZipWriter::new(File::create(path).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        for (n, d) in files {
            z.start_file(*n, o).unwrap();
            z.write_all(d).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn unpacks_inert_members_and_skips_the_rest() {
        let d = tmp("ok");
        let a = d.join("a.zip");
        zip_with(
            &a,
            &[
                ("bank/x.sfz", b"<region>"),
                ("bank/s/a.wav", b"RIFF"),
                ("bank/LICENSE", b"CC0"),
                ("bank/run.sh", b"rm -rf /"),
                ("bank/x.exe", b"MZ"),
            ],
        );
        let out = d.join("out");
        let st = extract(&a, Archive::Zip, &out).unwrap();
        assert_eq!(st.files, 3);
        assert_eq!(st.skipped, 2);
        assert!(out.join("bank/x.sfz").is_file());
        assert!(!out.join("bank/run.sh").exists());
        assert!(!out.join("bank/x.exe").exists());
    }

    #[test]
    fn refuses_a_path_that_escapes() {
        let d = tmp("esc");
        for bad in [
            "../evil.sf2",
            "/abs/evil.sf2",
            "a/../../evil.sf2",
            "a\\..\\evil.sf2",
        ] {
            let a = d.join("e.zip");
            // `zip` keeps the name verbatim when written with start_file.
            zip_with(&a, &[(bad, b"x")]);
            let out = d.join("out");
            let _ = fs::remove_dir_all(&out);
            let r = extract(&a, Archive::Zip, &out);
            assert!(r.is_err(), "{bad} was accepted");
            assert!(!d.join("evil.sf2").exists());
        }
    }

    fn tar_bytes(entries: &[(&str, tar::EntryType, &[u8], Option<&str>)]) -> Vec<u8> {
        let mut b = tar::Builder::new(Vec::new());
        for (name, ty, data, link) in entries {
            let mut h = tar::Header::new_gnu();
            h.set_entry_type(*ty);
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            // `set_path` refuses `..`; write the name field by hand to test the reader.
            let nb = name.as_bytes();
            h.as_old_mut().name[..nb.len()].copy_from_slice(nb);
            if let Some(l) = link {
                h.set_link_name(l).unwrap();
            }
            h.set_cksum();
            b.append(&h, &data[..]).unwrap();
        }
        b.into_inner().unwrap()
    }

    #[test]
    fn tar_gz_unpacks_and_refuses_links_and_escapes() {
        use flate2::{write::GzEncoder, Compression};
        let d = tmp("tar");
        let gz = |bytes: &[u8], f: &Path| {
            let mut e = GzEncoder::new(File::create(f).unwrap(), Compression::fast());
            e.write_all(bytes).unwrap();
            e.finish().unwrap();
        };
        let ok = d.join("ok.tar.gz");
        gz(
            &tar_bytes(&[
                ("x/", tar::EntryType::Directory, b"", None),
                ("x/a.sf2", tar::EntryType::Regular, b"sfbk", None),
            ]),
            &ok,
        );
        let st = extract(&ok, Archive::TarGz, &d.join("o1")).unwrap();
        assert_eq!(st.files, 1);
        assert!(d.join("o1/x/a.sf2").is_file());

        let link = d.join("link.tar.gz");
        gz(
            &tar_bytes(&[("x/l.sf2", tar::EntryType::Symlink, b"", Some("/etc/passwd"))]),
            &link,
        );
        assert!(extract(&link, Archive::TarGz, &d.join("o2")).is_err());

        let esc = d.join("esc.tar.gz");
        gz(
            &tar_bytes(&[("../evil.sf2", tar::EntryType::Regular, b"x", None)]),
            &esc,
        );
        assert!(extract(&esc, Archive::TarGz, &d.join("o3")).is_err());
        assert!(!d.join("evil.sf2").exists());
    }

    #[test]
    fn the_unpack_size_is_capped() {
        let mut stats = Stats {
            files: 0,
            bytes: MAX_UNPACKED - 4,
            skipped: 0,
        };
        let d = tmp("cap");
        let mut src: &[u8] = &[0u8; 64];
        let r = write_member(&d, "big.wav", &mut src, &mut stats, false);
        assert!(r.is_err());
    }

    #[test]
    fn inert_types() {
        assert!(inert(Path::new("a/B.SF2")));
        assert!(inert(Path::new("LICENSE")));
        assert!(inert(Path::new("README.txt")));
        assert!(!inert(Path::new("install.sh")));
        assert!(!inert(Path::new("a.dll")));
        assert!(!inert(Path::new(".bashrc")));
    }
}
