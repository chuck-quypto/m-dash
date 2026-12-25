//! Notes slow startup steps and long waits for the collector lock in `timing.log`, beside the
//! usage database, so a slow launch can be diagnosed afterwards. Lines hold only a step name or
//! source location and a duration: never paths, accounts, or usage.

use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Steps shorter than this are not recorded.
pub const SLOW: Duration = Duration::from_millis(500);
const MAX_BYTES: u64 = 64 * 1024;

static FILE: OnceLock<PathBuf> = OnceLock::new();

/// Starts recording into `directory`. Until then (and in tests) nothing is written.
pub fn init(directory: &std::path::Path) {
    let _ = FILE.set(directory.join("timing.log"));
}

/// Best-effort: appends one line when `elapsed` is at least [`SLOW`]. The file is replaced by
/// a fresh one once it passes 64 KB, keeping the previous one as `timing.log.old`.
pub fn record(what: &str, elapsed: Duration) {
    if elapsed < SLOW {
        return;
    }
    let Some(path) = FILE.get() else {
        return;
    };
    if std::fs::metadata(path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
        let _ = std::fs::rename(path, path.with_extension("log.old"));
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(
            file,
            "{} {what} {} ms",
            crate::collector::now(),
            elapsed.as_millis()
        );
    }
}

/// Times consecutive steps of one task, recording each slow step as `task:step`.
pub struct Steps {
    task: &'static str,
    started: Instant,
    lap: Instant,
}

impl Steps {
    pub fn new(task: &'static str) -> Self {
        let now = Instant::now();
        Self {
            task,
            started: now,
            lap: now,
        }
    }

    pub fn step(&mut self, name: &str) {
        let now = Instant::now();
        record(&format!("{}:{name}", self.task), now - self.lap);
        self.lap = now;
    }

    pub fn finish(self) {
        record(&format!("{}:total", self.task), self.started.elapsed());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_only_slow_steps_and_rotates_a_full_log() {
        let directory = std::env::temp_dir().join(format!("m-dash-timing-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        init(&directory);
        let path = directory.join("timing.log");
        let _ = std::fs::remove_file(&path);
        record("fast", Duration::from_millis(10));
        assert!(!path.exists());
        record("setup:open", Duration::from_millis(1500));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.ends_with(" setup:open 1500 ms\n"), "{text}");
        std::fs::write(&path, vec![b'x'; MAX_BYTES as usize + 1]).unwrap();
        record("refresh:total", Duration::from_secs(2));
        assert!(std::fs::read_to_string(&path)
            .unwrap()
            .ends_with(" refresh:total 2000 ms\n"));
        assert!(path.with_extension("log.old").exists());
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
