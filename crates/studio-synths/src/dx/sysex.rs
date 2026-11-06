//! Reads Yamaha DX7 SysEx: 32-voice cartridge dumps (packed VMEM, 4104 bytes, or the bare
//! 4096-byte bank) and single-voice dumps (VCED, 163 bytes), and turns each voice into
//! `synth.dx` parameter values, so the thousands of DX7 patches out there load as they are.
//!
//! Runs off the audio thread (it allocates); apply the result as parameter commands.

use super::INFO;

/// One DX7 voice as `synth.dx` parameters (every id is one of `INFO.params`).
#[derive(Debug, Clone, PartialEq)]
pub struct DxVoice {
    pub name: String,
    pub params: Vec<(&'static str, f32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SysexError {
    /// Not a DX7 voice or bank dump.
    NotDx7,
    /// The dump ends before its data does.
    Truncated,
}

impl std::fmt::Display for SysexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SysexError::NotDx7 => write!(f, "not a DX7 voice or 32-voice bank SysEx"),
            SysexError::Truncated => write!(f, "DX7 SysEx is truncated"),
        }
    }
}

impl std::error::Error for SysexError {}

const BULK_HEADER: [u8; 4] = [0xF0, 0x43, 0x09, 0x20];
const VOICE_HEADER: [u8; 4] = [0xF0, 0x43, 0x00, 0x01];
const BANK_BYTES: usize = 4096;
const PACKED_VOICE: usize = 128;
const VCED_BYTES: usize = 155;

/// Every voice in a DX7 dump: 32 for a bank, 1 for a single voice.
pub fn parse(bytes: &[u8]) -> Result<Vec<DxVoice>, SysexError> {
    // Bulk dump: F0 43 0n 09 20 00 <4096> <checksum> F7 (channel nibble ignored).
    if bytes.len() >= 6 && matches_header(bytes, &BULK_HEADER) {
        let data = bytes.get(6..6 + BANK_BYTES).ok_or(SysexError::Truncated)?;
        return Ok(parse_bank(data));
    }
    // Single voice: F0 43 0n 00 01 1B <155> <checksum> F7.
    if bytes.len() >= 6 && matches_header(bytes, &VOICE_HEADER) {
        let data = bytes.get(6..6 + VCED_BYTES).ok_or(SysexError::Truncated)?;
        return Ok(vec![parse_vced(data)]);
    }
    // A bare bank without the SysEx wrapper.
    if bytes.len() == BANK_BYTES {
        return Ok(parse_bank(bytes));
    }
    Err(SysexError::NotDx7)
}

fn matches_header(bytes: &[u8], header: &[u8; 4]) -> bool {
    bytes[0] == header[0]
        && bytes[1] == header[1]
        && bytes[2] & 0xF0 == 0
        && bytes[3] == header[2]
        && bytes[4] == header[3]
}

fn parse_bank(data: &[u8]) -> Vec<DxVoice> {
    data.chunks_exact(PACKED_VOICE).map(parse_packed).collect()
}

/// Collects values by id, clamped to the parameter's range, with `'static` ids from `INFO`.
struct Builder {
    params: Vec<(&'static str, f32)>,
}

impl Builder {
    fn set(&mut self, id: &str, value: f32) {
        if let Some(p) = INFO.params.iter().find(|p| p.id == id) {
            self.params.push((p.id, value.clamp(p.min, p.max)));
        }
    }

    fn op(&mut self, op: usize, field: &str, value: u8) {
        let id = format!("op{op}_{field}");
        self.set(&id, value as f32);
    }
}

struct OpValues {
    rates: [u8; 4],
    levels: [u8; 4],
    rate_scale: u8,
    ams: u8,
    vel: u8,
    level: u8,
    mode: u8,
    coarse: u8,
    fine: u8,
    /// 0..14, 7 = centre.
    detune: u8,
    /// Keyboard level scaling: break point, left/right depth, left/right curve (0..3).
    bp: u8,
    ld: u8,
    rd: u8,
    lc: u8,
    rc: u8,
}

struct GlobalValues {
    algorithm: u8,
    feedback: u8,
    lfo_speed: u8,
    lfo_delay: u8,
    lfo_pmd: u8,
    lfo_amd: u8,
    lfo_wave: u8,
    pms: u8,
    /// 0..48, 24 = no transpose.
    transpose: u8,
    pitch_rates: [u8; 4],
    pitch_levels: [u8; 4],
    osc_sync: u8,
    lfo_sync: u8,
}

fn build(name: &[u8], ops: &[OpValues; 6], g: &GlobalValues) -> DxVoice {
    let mut b = Builder {
        params: Vec::with_capacity(150),
    };
    // The dump lists OP6 first.
    for (i, o) in ops.iter().enumerate() {
        let n = 6 - i;
        for (k, r) in o.rates.iter().enumerate() {
            b.op(n, ["r1", "r2", "r3", "r4"][k], *r);
        }
        for (k, l) in o.levels.iter().enumerate() {
            b.op(n, ["l1", "l2", "l3", "l4"][k], *l);
        }
        b.op(n, "rate_scale", o.rate_scale);
        b.op(n, "ams", o.ams);
        b.op(n, "vel", o.vel);
        b.op(n, "level", o.level);
        b.op(n, "mode", o.mode & 1);
        b.op(n, "coarse", o.coarse);
        b.op(n, "fine", o.fine);
        b.set(&format!("op{n}_detune"), o.detune as f32 - 7.0);
        b.op(n, "bp", o.bp);
        b.op(n, "ld", o.ld);
        b.op(n, "rd", o.rd);
        b.op(n, "lc", o.lc & 3);
        b.op(n, "rc", o.rc & 3);
    }
    b.set("algorithm", g.algorithm as f32);
    b.set("feedback", g.feedback as f32);
    b.set("lfo_speed", g.lfo_speed as f32);
    b.set("lfo_delay", g.lfo_delay as f32);
    b.set("lfo_pmd", g.lfo_pmd as f32);
    b.set("lfo_amd", g.lfo_amd as f32);
    b.set("lfo_wave", g.lfo_wave as f32);
    b.set("pms", g.pms as f32);
    b.set("transpose", g.transpose as f32 - 24.0);
    for k in 0..4 {
        b.set(
            ["pitch_r1", "pitch_r2", "pitch_r3", "pitch_r4"][k],
            g.pitch_rates[k] as f32,
        );
        b.set(
            ["pitch_l1", "pitch_l2", "pitch_l3", "pitch_l4"][k],
            g.pitch_levels[k] as f32,
        );
    }
    b.set("osc_sync", (g.osc_sync & 1) as f32);
    b.set("lfo_sync", (g.lfo_sync & 1) as f32);
    let name = name
        .iter()
        .map(|&c| {
            if (32..127).contains(&c) {
                c as char
            } else {
                ' '
            }
        })
        .collect::<String>()
        .trim()
        .to_string();
    DxVoice {
        name,
        params: b.params,
    }
}

/// A 128-byte packed voice from a 32-voice bank.
fn parse_packed(v: &[u8]) -> DxVoice {
    let ops: [OpValues; 6] = std::array::from_fn(|i| {
        let o = &v[i * 17..i * 17 + 17];
        OpValues {
            rates: [o[0], o[1], o[2], o[3]],
            levels: [o[4], o[5], o[6], o[7]],
            rate_scale: o[12] & 0x07,
            detune: (o[12] >> 3) & 0x0F,
            ams: o[13] & 0x03,
            vel: (o[13] >> 2) & 0x07,
            level: o[14],
            mode: o[15] & 0x01,
            coarse: (o[15] >> 1) & 0x1F,
            fine: o[16],
            bp: o[8],
            ld: o[9],
            rd: o[10],
            lc: o[11] & 0x03,
            rc: (o[11] >> 2) & 0x03,
        }
    });
    let g = GlobalValues {
        algorithm: v[110] & 0x1F,
        feedback: v[111] & 0x07,
        lfo_speed: v[112],
        lfo_delay: v[113],
        lfo_pmd: v[114],
        lfo_amd: v[115],
        lfo_wave: (v[116] >> 1) & 0x07,
        pms: (v[116] >> 4) & 0x07,
        transpose: v[117],
        pitch_rates: [v[102], v[103], v[104], v[105]],
        pitch_levels: [v[106], v[107], v[108], v[109]],
        osc_sync: (v[111] >> 3) & 0x01,
        lfo_sync: v[116] & 0x01,
    };
    build(&v[118..128], &ops, &g)
}

/// A 155-byte unpacked single voice (VCED).
fn parse_vced(v: &[u8]) -> DxVoice {
    let ops: [OpValues; 6] = std::array::from_fn(|i| {
        let o = &v[i * 21..i * 21 + 21];
        OpValues {
            rates: [o[0], o[1], o[2], o[3]],
            levels: [o[4], o[5], o[6], o[7]],
            rate_scale: o[13],
            ams: o[14],
            vel: o[15],
            level: o[16],
            mode: o[17],
            coarse: o[18],
            fine: o[19],
            detune: o[20],
            bp: o[8],
            ld: o[9],
            rd: o[10],
            lc: o[11],
            rc: o[12],
        }
    });
    let g = GlobalValues {
        algorithm: v[134],
        feedback: v[135],
        lfo_speed: v[137],
        lfo_delay: v[138],
        lfo_pmd: v[139],
        lfo_amd: v[140],
        lfo_wave: v[142],
        pms: v[143],
        transpose: v[144],
        pitch_rates: [v[126], v[127], v[128], v[129]],
        pitch_levels: [v[130], v[131], v[132], v[133]],
        osc_sync: v[136],
        lfo_sync: v[141],
    };
    build(&v[145..155], &ops, &g)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A packed voice: OP1 a full-level carrier at ratio 2 with detune +3, alg 5, fb 6.
    fn packed_voice(name: &str) -> [u8; 128] {
        let mut v = [0u8; 128];
        for i in 0..6 {
            let o = &mut v[i * 17..i * 17 + 17];
            o[..4].copy_from_slice(&[99, 50, 40, 60]);
            o[4..8].copy_from_slice(&[99, 80, 70, 0]);
            o[12] = (7 << 3) | 2; // detune centre, rate scaling 2
            o[13] = (3 << 2) | 1; // velocity 3, AMS 1
            o[14] = 40;
            o[15] = 1 << 1; // ratio, coarse 1
            o[8] = 39; // break point C3
            o[9] = 10;
            o[10] = 20;
            o[11] = (2 << 2) | 1; // right +EXP, left -EXP
        }
        let op1 = &mut v[5 * 17..6 * 17];
        op1[12] = (10 << 3) | 2;
        op1[14] = 99;
        op1[15] = 2 << 1;
        op1[8] = 60;
        op1[10] = 99;
        op1[11] = 3 << 2; // right +LIN, left -LIN
        v[102..106].copy_from_slice(&[90, 80, 70, 60]);
        v[106..110].copy_from_slice(&[55, 48, 50, 45]);
        v[110] = 4;
        v[111] = (1 << 3) | 6;
        v[116] = (3 << 4) | (4 << 1); // LFO sync off
        v[117] = 24;
        v[118..118 + name.len()].copy_from_slice(name.as_bytes());
        v
    }

    fn value(voice: &DxVoice, id: &str) -> f32 {
        voice
            .params
            .iter()
            .find(|(p, _)| *p == id)
            .map(|(_, v)| *v)
            .unwrap()
    }

    #[test]
    fn reads_a_bank_dump_into_dx_params() {
        let mut syx = vec![0xF0, 0x43, 0x00, 0x09, 0x20, 0x00];
        for i in 0..32 {
            syx.extend_from_slice(&packed_voice(&format!("VOICE {i:02}")));
        }
        syx.extend_from_slice(&[0x00, 0xF7]);
        let voices = parse(&syx).unwrap();
        assert_eq!(voices.len(), 32);
        let v = &voices[3];
        assert_eq!(v.name, "VOICE 03");
        assert_eq!(value(v, "op1_level"), 99.0);
        assert_eq!(value(v, "op1_coarse"), 2.0);
        assert_eq!(value(v, "op1_detune"), 3.0);
        assert_eq!(value(v, "op2_level"), 40.0);
        assert_eq!(value(v, "op3_vel"), 3.0);
        assert_eq!(value(v, "op6_r2"), 50.0);
        assert_eq!(value(v, "algorithm"), 4.0);
        assert_eq!(value(v, "feedback"), 6.0);
        assert_eq!(value(v, "lfo_wave"), 4.0);
        assert_eq!(value(v, "pms"), 3.0);
        assert_eq!(value(v, "transpose"), 0.0);
        assert_eq!(value(v, "op1_bp"), 60.0);
        assert_eq!(value(v, "op1_rd"), 99.0);
        assert_eq!(value(v, "op1_lc"), 0.0);
        assert_eq!(value(v, "op1_rc"), 3.0);
        assert_eq!(value(v, "op4_bp"), 39.0);
        assert_eq!(value(v, "op4_ld"), 10.0);
        assert_eq!(value(v, "op4_rd"), 20.0);
        assert_eq!(value(v, "op4_lc"), 1.0);
        assert_eq!(value(v, "op4_rc"), 2.0);
        assert_eq!(value(v, "pitch_r1"), 90.0);
        assert_eq!(value(v, "pitch_r4"), 60.0);
        assert_eq!(value(v, "pitch_l1"), 55.0);
        assert_eq!(value(v, "pitch_l4"), 45.0);
        assert_eq!(value(v, "osc_sync"), 1.0);
        assert_eq!(value(v, "lfo_sync"), 0.0);
        // Every id is a real parameter and the voice plays.
        let mut dx = super::super::Dx::new(48_000.0);
        for &(id, x) in &v.params {
            assert!(INFO.params.iter().any(|p| p.id == id));
            studio_device::Instrument::set_param(&mut dx, id, x);
        }
        studio_device::Instrument::note_on(&mut dx, 60, 1.0);
        let (mut l, mut r) = (vec![0.0; 4_800], vec![0.0; 4_800]);
        studio_device::Instrument::render(&mut dx, &mut l, &mut r);
        assert!(l.iter().any(|x| x.abs() > 0.01) && l.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn reads_a_single_voice_dump() {
        let mut d = [0u8; 155];
        for i in 0..6 {
            let o = &mut d[i * 21..i * 21 + 21];
            o[..8].copy_from_slice(&[99, 99, 99, 99, 99, 99, 99, 0]);
            o[8] = 39;
            o[18] = 1;
            o[20] = 7;
        }
        // OP6 comes first: give it key scaling.
        d[8..13].copy_from_slice(&[50, 30, 70, 2, 1]);
        d[16] = 80;
        d[126..134].copy_from_slice(&[99, 50, 40, 30, 60, 52, 50, 40]);
        d[134] = 31;
        d[136] = 0;
        d[141] = 1;
        d[144] = 24;
        d[145..155].copy_from_slice(b"VCED VOICE");
        let mut syx = vec![0xF0, 0x43, 0x00, 0x00, 0x01, 0x1B];
        syx.extend_from_slice(&d);
        syx.extend_from_slice(&[0x00, 0xF7]);
        let v = &parse(&syx).unwrap()[0];
        assert_eq!(v.name, "VCED VOICE");
        assert_eq!(value(v, "op6_level"), 80.0);
        assert_eq!(value(v, "op6_bp"), 50.0);
        assert_eq!(value(v, "op6_ld"), 30.0);
        assert_eq!(value(v, "op6_rd"), 70.0);
        assert_eq!(value(v, "op6_lc"), 2.0);
        assert_eq!(value(v, "op6_rc"), 1.0);
        assert_eq!(value(v, "pitch_r2"), 50.0);
        assert_eq!(value(v, "pitch_l1"), 60.0);
        assert_eq!(value(v, "pitch_l4"), 40.0);
        assert_eq!(value(v, "algorithm"), 31.0);
        assert_eq!(value(v, "osc_sync"), 0.0);
        assert_eq!(value(v, "lfo_sync"), 1.0);
    }

    #[test]
    fn rejects_other_data_and_truncation() {
        assert_eq!(parse(b"hello"), Err(SysexError::NotDx7));
        assert_eq!(
            parse(&[0xF0, 0x43, 0x00, 0x09, 0x20, 0x00, 1, 2, 3]),
            Err(SysexError::Truncated)
        );
    }
}
