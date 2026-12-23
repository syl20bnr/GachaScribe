//! The compute stack's log records, on the engine's standard error, which
//! GachaScribe keeps in a file.
use std::io::Write as _;
use std::sync::OnceLock;
use std::time::Instant;

static STARTED: OnceLock<Instant> = OnceLock::new();

struct EngineLog;

/// Installs the log, once.
pub fn install() {
    STARTED.get_or_init(Instant::now);
    if log::set_logger(&EngineLog).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

impl log::Log for EngineLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let elapsed = STARTED.get().map_or(0.0, |at| at.elapsed().as_secs_f32());
        // Nobody left to read the log is no reason to stop.
        let _ = writeln!(
            std::io::stderr().lock(),
            "{elapsed:9.3} {:5} {} {}",
            record.level(),
            record.target(),
            record.args()
        );
    }

    fn flush(&self) {}
}
