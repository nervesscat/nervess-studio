//! Which audio API ("host") the studio plays and records through: the platform's default
//! (WASAPI on Windows, ALSA on Linux, CoreAudio on macOS), or, in a build with the `asio`
//! feature on Windows, ASIO whenever an ASIO driver is installed. ASIO is what audio
//! interfaces ship for low latency on Windows; WASAPI stays the fallback, and
//! `NERVESS_NO_ASIO=1` keeps a build with ASIO on WASAPI.
//!
//! Outputs and inputs use the same host, so on ASIO both run on the driver's one clock.

use cpal::traits::HostTrait;
use std::sync::OnceLock;

static CHOSEN: OnceLock<cpal::HostId> = OnceLock::new();

/// The host to open devices on (chosen once per process).
pub fn host() -> cpal::Host {
    cpal::host_from_id(*CHOSEN.get_or_init(choose)).unwrap_or_else(|_| cpal::default_host())
}

/// The chosen host's name as cpal gives it (`WASAPI`, `ASIO`, `ALSA`, ...).
pub fn host_name() -> &'static str {
    CHOSEN.get_or_init(choose).name()
}

fn choose() -> cpal::HostId {
    #[cfg(all(windows, feature = "asio"))]
    if std::env::var_os("NERVESS_NO_ASIO").is_none_or(|v| v.is_empty() || v == "0") {
        match cpal::host_from_id(cpal::HostId::Asio) {
            Ok(asio) if asio.default_output_device().is_some() => {
                eprintln!("audio: using ASIO");
                return cpal::HostId::Asio;
            }
            Ok(_) => eprintln!("audio: no ASIO driver with an output; using WASAPI"),
            Err(e) => eprintln!("audio: ASIO did not open ({e}); using WASAPI"),
        }
    }
    cpal::default_host().id()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_asio_the_platform_default_is_used() {
        if cfg!(all(windows, feature = "asio")) {
            return; // Depends on the drivers installed.
        }
        assert_eq!(host_name(), cpal::default_host().id().name());
        assert_eq!(host().id(), cpal::default_host().id());
    }
}
