//! `nervess image`: a waveform or a spectrogram of audio as a PNG, for people skimming renders
//! and agents that can see images.

use anyhow::{bail, Context, Result};
use std::path::Path;
use studio_engine::Stereo;

pub struct Canvas {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[u8; 3]>,
}

impl Canvas {
    fn new(w: usize, h: usize, bg: [u8; 3]) -> Self {
        Self {
            w,
            h,
            px: vec![bg; w * h],
        }
    }

    fn set(&mut self, x: usize, y: usize, c: [u8; 3]) {
        if x < self.w && y < self.h {
            self.px[y * self.w + x] = c;
        }
    }

    pub fn write_png(&self, path: &Path) -> Result<()> {
        let file =
            std::fs::File::create(path).with_context(|| format!("creating {}", path.display()))?;
        let mut enc =
            png::Encoder::new(std::io::BufWriter::new(file), self.w as u32, self.h as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header()?;
        let data: Vec<u8> = self.px.iter().flatten().copied().collect();
        w.write_image_data(&data)?;
        Ok(())
    }
}

const BG: [u8; 3] = [18, 20, 24];
const GRID: [u8; 3] = [44, 48, 56];
const PEAK: [u8; 3] = [78, 161, 211];
const RMS: [u8; 3] = [150, 210, 240];
const CLIP: [u8; 3] = [230, 70, 60];

/// Left channel on top, right below; peaks dark, RMS light, full-scale samples in red.
pub fn waveform(a: &Stereo, w: usize, h: usize) -> Canvas {
    let mut c = Canvas::new(w, h, BG);
    let lane = h / 2;
    for (k, ch) in [&a.left, &a.right].into_iter().enumerate() {
        let top = k * lane;
        let mid = top + lane / 2;
        let half = (lane / 2).saturating_sub(2).max(1) as f32;
        for x in 0..w {
            c.set(x, mid, GRID);
        }
        if ch.is_empty() {
            continue;
        }
        for x in 0..w {
            let lo = x * ch.len() / w;
            let hi = ((x + 1) * ch.len() / w).max(lo + 1).min(ch.len());
            let s = &ch[lo..hi];
            let (mn, mx) = s
                .iter()
                .fold((0f32, 0f32), |(a, b), &v| (a.min(v), b.max(v)));
            let rms = (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
            let y = |v: f32| (mid as f32 - v.clamp(-1.0, 1.0) * half).round() as usize;
            if mx - mn < 1e-6 {
                continue; // silence: leave the centre line
            }
            for yy in y(mx)..=y(mn) {
                c.set(x, yy, PEAK);
            }
            for yy in y(rms)..=y(-rms) {
                c.set(x, yy, RMS);
            }
            if mx >= 1.0 || mn <= -1.0 {
                c.set(x, top, CLIP);
                c.set(x, top + 1, CLIP);
            }
        }
    }
    c
}

/// In-place radix-2 FFT of `re`/`im` (length a power of two).
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -std::f32::consts::TAU / len as f32;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1f32, 0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let ncr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = ncr;
            }
        }
        len <<= 1;
    }
}

/// A heat colour for 0..1: black, purple, red, orange, pale yellow.
fn heat(t: f32) -> [u8; 3] {
    const STOPS: [[f32; 3]; 5] = [
        [0.0, 0.0, 0.02],
        [0.32, 0.07, 0.43],
        [0.75, 0.19, 0.30],
        [0.98, 0.55, 0.04],
        [0.99, 0.98, 0.75],
    ];
    let t = t.clamp(0.0, 1.0) * 4.0;
    let i = (t as usize).min(3);
    let f = t - i as f32;
    let (a, b) = (STOPS[i], STOPS[i + 1]);
    let mix = |k: usize| ((a[k] + (b[k] - a[k]) * f) * 255.0) as u8;
    [mix(0), mix(1), mix(2)]
}

/// Time across, log frequency (20 Hz to Nyquist) up, -100..0 dB as heat.
pub fn spectrogram(a: &Stereo, w: usize, h: usize) -> Canvas {
    const N: usize = 4096;
    let mut c = Canvas::new(w, h, heat(0.0));
    if a.is_empty() {
        return c;
    }
    let window: Vec<f32> = (0..N)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos())
        .collect();
    let norm = 2.0 / window.iter().sum::<f32>();
    let sr = a.sample_rate as f32;
    let (f_lo, f_hi) = (20f32, sr / 2.0);
    // The FFT bin range each row covers.
    let rows: Vec<(usize, usize)> = (0..h)
        .map(|y| {
            let frac = |y: f32| f_lo * (f_hi / f_lo).powf(y / h as f32);
            let a = frac((h - 1 - y) as f32) / sr * N as f32;
            let b = frac((h - y) as f32) / sr * N as f32;
            let lo = (a as usize).clamp(1, N / 2 - 1);
            (lo, (b as usize).clamp(lo + 1, N / 2))
        })
        .collect();
    let (mut re, mut im) = (vec![0f32; N], vec![0f32; N]);
    let mut mag = vec![0f32; N / 2];
    for x in 0..w {
        let centre = (x * a.len()) / w + a.len() / (2 * w);
        for i in 0..N {
            let at = (centre + i).checked_sub(N / 2).filter(|&k| k < a.len());
            re[i] = at.map_or(0.0, |k| (a.left[k] + a.right[k]) * 0.5) * window[i];
            im[i] = 0.0;
        }
        fft(&mut re, &mut im);
        for k in 0..N / 2 {
            mag[k] = (re[k] * re[k] + im[k] * im[k]).sqrt() * norm;
        }
        for (y, &(lo, hi)) in rows.iter().enumerate() {
            let m = mag[lo..hi].iter().copied().fold(0f32, f32::max);
            let db = 20.0 * m.max(1e-9).log10();
            c.set(x, y, heat((db + 100.0) / 100.0));
        }
    }
    c
}

pub fn render(a: &Stereo, out: &Path, spectro: bool, w: usize, h: usize) -> Result<()> {
    if !(64..=8192).contains(&w) || !(32..=4096).contains(&h) {
        bail!("width must be 64 to 8192 and height 32 to 4096");
    }
    let c = if spectro {
        spectrogram(a, w, h)
    } else {
        waveform(a, w, h)
    };
    c.write_png(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, secs: f32) -> Stereo {
        let n = (48_000.0 * secs) as usize;
        let v: Vec<f32> = (0..n)
            .map(|i| 0.5 * (std::f32::consts::TAU * hz * i as f32 / 48_000.0).sin())
            .collect();
        Stereo {
            sample_rate: 48_000,
            left: v.clone(),
            right: v,
        }
    }

    #[test]
    fn fft_finds_a_bin() {
        let n = 64;
        let mut re: Vec<f32> = (0..n)
            .map(|i| (std::f32::consts::TAU * 5.0 * i as f32 / n as f32).cos())
            .collect();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        let mags: Vec<f32> = (0..n / 2).map(|k| re[k].hypot(im[k])).collect();
        let best = (0..n / 2)
            .max_by(|&a, &b| mags[a].total_cmp(&mags[b]))
            .unwrap();
        assert_eq!(best, 5);
    }

    #[test]
    fn a_tone_lights_one_band_of_the_spectrogram() {
        let c = spectrogram(&tone(1000.0, 0.5), 32, 100);
        // The brightest row in the middle column sits where 1 kHz is on the log axis.
        let col: Vec<u32> = (0..100)
            .map(|y| c.px[y * 32 + 16].iter().map(|&v| v as u32).sum())
            .collect();
        let best = (0..100).max_by_key(|&y| col[y]).unwrap();
        let expect = 100.0 - 100.0 * (1000f32 / 20.0).ln() / (24_000f32 / 20.0).ln();
        assert!(
            (best as f32 - expect).abs() < 4.0,
            "row {best}, expected ~{expect}"
        );
    }

    #[test]
    fn the_waveform_draws_and_marks_clipping() {
        let mut a = tone(100.0, 0.2);
        a.left[100] = 1.0;
        let c = waveform(&a, 100, 80);
        assert!(c.px.contains(&PEAK));
        assert!(c.px.contains(&CLIP));
    }
}
