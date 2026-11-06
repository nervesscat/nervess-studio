//! Feeding a sidechain key (another track's signal) into a plugin's auxiliary input, shared by
//! the CLAP and VST3 processors. Audio thread: no allocation.

/// Frames `at..at + n` of a key buffer, as much of it as there is.
pub(crate) fn key_part(k: &[f32], at: usize, n: usize) -> &[f32] {
    let start = at.min(k.len());
    &k[start..(at + n).min(k.len())]
}

/// Writes a stereo signal into a bus's channels (`n` frames each): left/right into the first
/// two, their mix into a mono bus.
pub(crate) fn fill_bus(bus: &[*mut f32], left: &[f32], right: &[f32], n: usize) {
    let m = n.min(left.len()).min(right.len());
    // SAFETY: bus channels address at least `n` samples each and are distinct.
    match bus {
        [] => {}
        [mono] => {
            let o = unsafe { std::slice::from_raw_parts_mut(*mono, n) };
            for (o, (a, b)) in o[..m].iter_mut().zip(left.iter().zip(right)) {
                *o = 0.5 * (a + b);
            }
        }
        [l, r, ..] => {
            let (l, r) = unsafe {
                (
                    std::slice::from_raw_parts_mut(*l, n),
                    std::slice::from_raw_parts_mut(*r, n),
                )
            };
            l[..m].copy_from_slice(&left[..m]);
            r[..m].copy_from_slice(&right[..m]);
        }
    }
}
