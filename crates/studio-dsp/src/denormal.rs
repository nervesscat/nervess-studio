//! Denormal (subnormal) flushing for the audio thread.
//!
//! A filter, reverb or feedback delay decaying to silence passes through numbers below
//! `f32::MIN_POSITIVE`; on x86 every operation on them can take ~100x longer, so a quiet track
//! can cost more CPU than a loud one. [`FlushDenormals`] sets the CPU to flush them to zero
//! (FTZ/DAZ on x86-64, FZ on AArch64) for as long as it lives and restores the previous mode on
//! drop. The renderer holds one for every block; devices need not add tiny offsets themselves.

/// Flushes denormals to zero on this thread while it lives. Cheap (two register moves), does not
/// allocate; create one per audio block or per callback.
pub struct FlushDenormals {
    #[allow(dead_code)]
    saved: usize,
    // Not Send: the mode is per thread.
    _thread: std::marker::PhantomData<*const ()>,
}

impl FlushDenormals {
    #[inline]
    pub fn new() -> Self {
        let saved = get();
        set(saved | MASK);
        Self {
            saved,
            _thread: std::marker::PhantomData,
        }
    }
}

impl Default for FlushDenormals {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for FlushDenormals {
    #[inline]
    fn drop(&mut self) {
        set(self.saved);
    }
}

#[cfg(target_arch = "x86_64")]
const MASK: usize = 0x8040; // FTZ (bit 15) | DAZ (bit 6)

#[cfg(target_arch = "x86_64")]
#[inline]
fn get() -> usize {
    let mut csr: u32 = 0;
    // SAFETY: stores MXCSR into a local.
    unsafe {
        std::arch::asm!("stmxcsr [{}]", in(reg) &mut csr, options(nostack, preserves_flags));
    }
    csr as usize
}

#[cfg(target_arch = "x86_64")]
#[inline]
fn set(v: usize) {
    let csr = v as u32;
    // SAFETY: loads MXCSR from a local; only the denormal bits differ from the current value.
    unsafe {
        std::arch::asm!("ldmxcsr [{}]", in(reg) &csr, options(nostack, readonly, preserves_flags));
    }
}

#[cfg(target_arch = "aarch64")]
const MASK: usize = 1 << 24; // FPCR.FZ

#[cfg(target_arch = "aarch64")]
#[inline]
fn get() -> usize {
    let v: u64;
    // SAFETY: reads FPCR.
    unsafe {
        std::arch::asm!("mrs {}, fpcr", out(reg) v, options(nomem, nostack, preserves_flags));
    }
    v as usize
}

#[cfg(target_arch = "aarch64")]
#[inline]
fn set(v: usize) {
    // SAFETY: writes FPCR; only FZ differs from the current value.
    unsafe {
        std::arch::asm!("msr fpcr, {}", in(reg) v as u64, options(nomem, nostack, preserves_flags));
    }
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
const MASK: usize = 0;

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
#[inline]
fn get() -> usize {
    0
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
#[inline]
fn set(_: usize) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny() -> f32 {
        // Computed at run time so the compiler cannot fold it.
        std::hint::black_box(f32::MIN_POSITIVE) * std::hint::black_box(0.25)
    }

    #[test]
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn flushes_while_alive_and_restores_after() {
        assert!(tiny() > 0.0, "subnormals exist by default");
        {
            let _g = FlushDenormals::new();
            assert_eq!(tiny(), 0.0);
            {
                let _nested = FlushDenormals::new();
                assert_eq!(tiny(), 0.0);
            }
            assert_eq!(tiny(), 0.0, "nested guard restores the outer mode");
        }
        assert!(tiny() > 0.0);
        // Normal numbers are untouched.
        let _g = FlushDenormals::new();
        assert_eq!(std::hint::black_box(1.5f32) * 2.0, 3.0);
    }
}
