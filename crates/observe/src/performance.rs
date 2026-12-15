//! On-demand measurements for this process only. No background sampler.
use crate::host::read_text;
use devbox_protocol::system::{DaemonPerformance, SystemError};
use nix::time::ClockId;
use std::{
    path::Path,
    time::{Duration, Instant},
};

fn process_time() -> Result<Duration, SystemError> {
    ClockId::CLOCK_PROCESS_CPUTIME_ID
        .now()
        .map(Duration::from)
        .map_err(|_| SystemError::Unavailable)
}

fn resident_bytes(status: &str) -> Option<u64> {
    let mut fields = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))?
        .split_ascii_whitespace();
    let kb = fields.next()?.parse::<u64>().ok()?;
    if kb == 0 || fields.next()? != "kB" || fields.next().is_some() {
        return None;
    }
    kb.checked_mul(1024)
}

fn measurement(
    cpu: Duration,
    elapsed: Duration,
    rss_bytes: u64,
) -> Result<DaemonPerformance, SystemError> {
    let sample_ms = u64::try_from(elapsed.as_millis()).map_err(|_| SystemError::Unavailable)?;
    if sample_ms == 0 {
        return Err(SystemError::Unavailable);
    }
    Ok(DaemonPerformance {
        // All threads of this process, so one saturated core means 100%.
        cpu_percent: 100.0 * cpu.as_secs_f64() / elapsed.as_secs_f64(),
        sample_ms,
        rss_bytes,
    })
}

pub async fn daemon_performance() -> Result<DaemonPerformance, SystemError> {
    let started = Instant::now();
    let before = process_time()?;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let cpu = process_time()?
        .checked_sub(before)
        .ok_or(SystemError::Unavailable)?;
    let elapsed = started.elapsed();
    let rss_bytes = tokio::task::spawn_blocking(|| {
        let status = read_text(Path::new("/proc/self/status"), 65_536).ok()?;
        resident_bytes(&status)
    })
    .await
    .ok()
    .flatten()
    .ok_or(SystemError::Unavailable)?;
    measurement(cpu, elapsed, rss_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rss_uses_only_the_current_resident_size_and_checks_the_unit_and_range() {
        let status = "VmPeak:\t878644 kB\nVmHWM:\t54800 kB\nVmRSS:\t  32768 kB\nRssAnon: 1500 kB";
        assert_eq!(resident_bytes(status), Some(32 * 1024 * 1024));
        for bad in [
            "",
            "VmHWM: 1 kB",
            "VmRSS: -1 kB",
            "VmRSS: 2",
            "VmRSS: 0 kB",
            "VmRSS: 2 B",
            "VmRSS: 2 kB extra",
            "VmRSS: 18446744073709551615 kB",
        ] {
            assert_eq!(resident_bytes(bad), None);
        }
    }

    #[test]
    fn cpu_uses_the_actual_window_and_does_not_cap_multicore_activity() {
        let ms = Duration::from_millis;
        let delayed = measurement(ms(125), ms(1000), 100).expect("valid sample");
        assert_eq!(delayed.sample_ms, 1000);
        assert!((delayed.cpu_percent - 12.5).abs() < 1e-9);
        let busy = measurement(ms(875), ms(500), 1024).expect("valid sample");
        assert!((busy.cpu_percent - 175.0).abs() < 1e-9);
        assert!(measurement(ms(1), Duration::ZERO, 1024).is_err());
    }
}
