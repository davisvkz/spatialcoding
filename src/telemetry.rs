//! Logging and tracing: where the app's events go, panics, and slow frames.
//!
//! The app logs with [`tracing`]. [`init`] (called by `main`, never by the
//! library, so tests run without a global subscriber) sends events to two
//! places with their own filters:
//!
//! - stderr, as text, filtered by `RUST_LOG` (default `warn`);
//! - a JSON-lines file per run of the program in [`log_dir`]
//!   (`app-YYYYMMDD-HHMMSS-PID.jsonl`, UTC), filtered by `SPATIALCODING_LOG`
//!   (default [`DEFAULT_FILE_FILTER`]; `off` writes no file); the last
//!   [`KEPT_FILES`] runs of each mode are kept. Every span that closes writes
//!   its `time.busy` and `time.idle` there, so a background job's span is its
//!   duration.
//!
//! The `log` records of dependencies (eframe, notify, ureq) reach both through
//! the `tracing-log` bridge. Hot per-frame code is measured with `profiling`
//! (Tracy) and [`crate::probe`], not with spans; [`FrameWatch`] turns the
//! probe's parts of a slow frame into one warning, and its watchdog thread
//! warns about a frame that has not ended at all, naming the part still
//! running. A GUI run also logs its machine ([`log_environment`]) and the
//! minute summary of frame times carries the process's memory.

use std::any::Any;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use tracing_subscriber::fmt::format::FmtSpan;
use tracing_subscriber::prelude::*;
use tracing_subscriber::{fmt, EnvFilter};

/// What the file keeps when `SPATIALCODING_LOG` is not set: the app's own
/// debug events (every background job's span) and the dependencies' warnings
/// (at info, wgpu alone writes hundreds of lines at start).
pub const DEFAULT_FILE_FILTER: &str = "warn,spatialcoding=debug";
/// How many files (runs) of each mode are kept.
pub const KEPT_FILES: usize = 30;

/// Which process logs: the first word of the file's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    App,
    Mcp,
}

impl Mode {
    fn prefix(self) -> &'static str {
        match self {
            Mode::App => "app",
            Mode::Mcp => "mcp",
        }
    }
}

/// Keeps the file writer's thread alive; dropping it flushes what is queued.
/// Hold it until the end of `main`.
#[must_use = "dropping the guard stops writing the log file"]
pub struct Guard {
    _file: Option<tracing_appender::non_blocking::WorkerGuard>,
    /// This run's log file, when one is written.
    pub file: Option<PathBuf>,
}

impl Guard {
    /// Ends the process with `code` once the queued lines are in the file:
    /// `std::process::exit` runs no destructor, so without this the last
    /// lines (usually the error that explains the exit) can be lost.
    pub fn exit(self, code: i32) -> ! {
        drop(self);
        std::process::exit(code)
    }
}

/// Where the log files go: `SPATIALCODING_LOG_DIR`, else
/// `$XDG_STATE_HOME/spatial/logs`, else `~/.local/state/spatial/logs`.
pub fn log_dir() -> Option<PathBuf> {
    log_dir_from(|name| std::env::var_os(name))
}

fn log_dir_from(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let set = |name: &str| {
        var(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    if let Some(dir) = set("SPATIALCODING_LOG_DIR") {
        return Some(dir);
    }
    let state = set("XDG_STATE_HOME")
        .or_else(|| set("HOME").map(|home| home.join(".local").join("state")))?;
    Some(state.join("spatial").join("logs"))
}

/// The name of the log file of a run started at `unix_secs` (UTC) by process
/// `pid`: `app-20261201-124230-4242.jsonl`. Names sort by start time.
fn run_file_name(mode: Mode, unix_secs: u64, pid: u32) -> String {
    let (days, secs) = (unix_secs / 86_400, unix_secs % 86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let (h, m, s) = (secs / 3_600, secs % 3_600 / 60, secs % 60);
    format!(
        "{}-{year:04}{month:02}{day:02}-{h:02}{m:02}{s:02}-{pid}.jsonl",
        mode.prefix()
    )
}

/// Removes the oldest log files of `mode` in `dir` so that `keep` are left.
fn prune(dir: &std::path::Path, mode: Mode, keep: usize) {
    let start = format!("{}-", mode.prefix());
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut runs: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(&start) && name.ends_with(".jsonl"))
        })
        .collect();
    runs.sort();
    let extra = runs.len().saturating_sub(keep);
    for old in &runs[..extra] {
        let _ = std::fs::remove_file(old);
    }
}

/// Creates this run's log file in `dir`, after removing old runs.
fn create_run_file(dir: &std::path::Path, mode: Mode) -> std::io::Result<(PathBuf, std::fs::File)> {
    std::fs::create_dir_all(dir)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let path = dir.join(run_file_name(mode, now, std::process::id()));
    // The new file counts among the kept ones.
    prune(dir, mode, KEPT_FILES.saturating_sub(1));
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    Ok((path, file))
}

/// The filter of the file, or `None` when the file is turned off.
fn file_filter_from(value: Option<String>) -> Option<String> {
    match value.as_deref().map(str::trim) {
        None | Some("") => Some(DEFAULT_FILE_FILTER.to_string()),
        Some(off) if off.eq_ignore_ascii_case("off") => None,
        Some(filter) => Some(filter.to_string()),
    }
}

/// Installs the global subscriber (stderr and this run's file) and the panic
/// hook. Call once, first thing in `main`.
pub fn init(mode: Mode) -> Guard {
    let stderr_filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"));
    let stderr = fmt::layer()
        .with_writer(std::io::stderr)
        .with_filter(stderr_filter);

    let mut file_error = None;
    let mut log_file = None;
    let mut guard = None;
    let file = match (
        file_filter_from(std::env::var("SPATIALCODING_LOG").ok()),
        log_dir(),
    ) {
        (Some(filter), Some(folder)) => match create_run_file(&folder, mode) {
            Ok((path, file)) => {
                let (writer, worker) = tracing_appender::non_blocking(file);
                guard = Some(worker);
                log_file = Some(path);
                let filter = EnvFilter::try_new(&filter).unwrap_or_else(|e| {
                        file_error = Some(format!("SPATIALCODING_LOG {filter:?} is not a filter ({e}); using {DEFAULT_FILE_FILTER:?}"));
                        EnvFilter::new(DEFAULT_FILE_FILTER)
                    });
                Some(
                    fmt::layer()
                        .json()
                        .with_writer(writer)
                        .with_thread_names(true)
                        .with_current_span(true)
                        .with_span_list(false)
                        .with_span_events(FmtSpan::CLOSE)
                        .with_filter(filter),
                )
            }
            Err(e) => {
                file_error = Some(format!("no log file in {}: {e}", folder.display()));
                None
            }
        },
        _ => None,
    };

    if let Err(e) = tracing_subscriber::registry()
        .with(stderr)
        .with(file)
        .try_init()
    {
        eprintln!("logging not started: {e}");
    }
    if let Some(error) = file_error {
        tracing::warn!("{error}");
    }
    install_panic_hook();
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        commit = env!("SPATIALCODING_COMMIT"),
        build = if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        mode = mode.prefix(),
        pid = std::process::id(),
        log_file = log_file.as_ref().map(|f| f.display().to_string()),
        "SpatialCoding started"
    );
    Guard {
        _file: guard,
        file: log_file,
    }
}

/// Logs every panic, on any thread, with its thread, place, message and a
/// backtrace, then runs the hook that was there before (which prints it).
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        tracing::error!(
            target: "spatialcoding::panic",
            thread = thread.name().unwrap_or("<unnamed>"),
            location = location.as_deref().unwrap_or("<unknown>"),
            backtrace = %std::backtrace::Backtrace::force_capture(),
            "panic: {}",
            panic_message(info.payload())
        );
        previous(info);
    }));
}

/// The text a panic was raised with.
fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "<a value that is not text>".to_string()
    }
}

/// Logs that the background job of the current span failed: a warning, or a
/// debug event when the folder is only not a Git repository (expected, and
/// asked again on every refresh).
pub fn job_failed(error: &dyn std::fmt::Display) {
    let error = error.to_string();
    if error.starts_with("Not a Git repository") {
        tracing::debug!(%error, "job failed");
    } else {
        tracing::warn!(%error, "job failed");
    }
}

/// Logs that a background job's thread stopped without answering (it
/// panicked; the panic hook logged why).
pub fn worker_lost(job: &'static str) {
    tracing::error!(job, "background job stopped without an answer");
}

/// Milliseconds of a duration, for the fields of an event.
pub fn ms(duration: Duration) -> f64 {
    (duration.as_secs_f64() * 1e5).round() / 1e2
}

/// Watches the time of every frame: a frame over the threshold is a warning
/// with the time of its parts (at most one a second; the others are counted),
/// and every [`FrameWatch::SUMMARY_EVERY`] a summary of the frame times.
pub struct FrameWatch {
    threshold: Option<Duration>,
    last_warning: Option<Instant>,
    suppressed: u32,
    window_start: Option<Instant>,
    window: Vec<Duration>,
    slow_in_window: u32,
}

/// A frame over the threshold.
#[derive(Debug, PartialEq)]
pub struct SlowFrame {
    pub total: Duration,
    /// The parts of the frame, slowest first.
    pub parts: Vec<(&'static str, Duration)>,
    /// Slow frames not reported since the last warning.
    pub suppressed: u32,
}

/// The frame times of the last window.
#[derive(Debug, PartialEq)]
pub struct FrameSummary {
    pub frames: usize,
    pub slow: u32,
    pub p50: Duration,
    pub p95: Duration,
    pub max: Duration,
    pub over: Duration,
}

impl FrameWatch {
    pub const SUMMARY_EVERY: Duration = Duration::from_secs(60);
    const WARN_EVERY: Duration = Duration::from_secs(1);

    /// `threshold` `None` reports no slow frame, only the summaries.
    pub fn new(threshold: Option<Duration>) -> Self {
        Self {
            threshold,
            last_warning: None,
            suppressed: 0,
            window_start: None,
            window: Vec::new(),
            slow_in_window: 0,
        }
    }

    /// The threshold from `SPATIALCODING_SLOW_FRAME_MS` (`0` turns the
    /// warnings off), else 50 ms in a release build and 200 ms in a debug one.
    pub fn from_env() -> Self {
        Self::new(threshold_from(
            std::env::var("SPATIALCODING_SLOW_FRAME_MS").ok(),
            cfg!(debug_assertions),
        ))
    }

    pub fn threshold(&self) -> Option<Duration> {
        self.threshold
    }

    /// One frame took `total`, with these parts. Returns what to report.
    pub fn observe(
        &mut self,
        now: Instant,
        total: Duration,
        parts: &[(&'static str, Duration)],
    ) -> (Option<SlowFrame>, Option<FrameSummary>) {
        let start = *self.window_start.get_or_insert(now);
        self.window.push(total);
        let mut slow = None;
        if self.threshold.is_some_and(|threshold| total >= threshold) {
            self.slow_in_window += 1;
            if self
                .last_warning
                .is_none_or(|last| now.duration_since(last) >= Self::WARN_EVERY)
            {
                let mut parts = parts.to_vec();
                parts.sort_by_key(|part| std::cmp::Reverse(part.1));
                slow = Some(SlowFrame {
                    total,
                    parts,
                    suppressed: std::mem::take(&mut self.suppressed),
                });
                self.last_warning = Some(now);
            } else {
                self.suppressed += 1;
            }
        }
        let mut summary = None;
        if now.duration_since(start) >= Self::SUMMARY_EVERY {
            let mut times = std::mem::take(&mut self.window);
            times.sort();
            let at = |q: f64| times[((times.len() - 1) as f64 * q).round() as usize];
            summary = Some(FrameSummary {
                frames: times.len(),
                slow: std::mem::take(&mut self.slow_in_window),
                p50: at(0.5),
                p95: at(0.95),
                max: *times.last().expect("this frame is in the window"),
                over: now.duration_since(start),
            });
            self.window_start = Some(now);
        }
        (slow, summary)
    }

    /// Turns the watch on for the process: the probe keeps the parts of each
    /// frame from now on, and the `frame-watchdog` thread starts (see
    /// [`StuckWatch`]). The binary calls it; tests leave it off.
    pub fn enable() {
        crate::probe::watch_frames(true);
        static WATCHDOG: std::sync::Once = std::sync::Once::new();
        WATCHDOG.call_once(|| spawn_watchdog(StuckWatch::from_env()));
    }

    /// Whether [`Self::enable`] was called.
    pub fn enabled() -> bool {
        crate::probe::watching_frames()
    }

    /// A frame starts on this thread.
    pub fn begin(&self) {
        crate::probe::begin_frame();
        FRAME_COUNT.fetch_add(1, Ordering::Relaxed);
        FRAME_STARTED.store(since_base(Instant::now()), Ordering::Relaxed);
    }

    /// The frame begun with [`Self::begin`] took `total`: logs what it calls
    /// for, with the probe's parts. `nodes` and `edges` say how much was on
    /// the canvas.
    pub fn record(&mut self, total: Duration, nodes: usize, edges: usize) {
        FRAME_STARTED.store(0, Ordering::Relaxed);
        let frame = FRAME_COUNT.load(Ordering::Relaxed);
        if STUCK_REPORTED.load(Ordering::Relaxed) == frame {
            tracing::info!(target: "spatialcoding::frame", frame, total_ms = ms(total), "frame unstuck");
        }
        let parts = crate::probe::frame();
        let (slow, summary) = self.observe(Instant::now(), total, &parts);
        if let Some(slow) = slow {
            let parts = slow
                .parts
                .iter()
                .filter(|(_, time)| *time >= Duration::from_micros(100))
                .map(|(name, time)| format!("{name}={:.1}ms", time.as_secs_f64() * 1e3))
                .collect::<Vec<_>>()
                .join(", ");
            tracing::warn!(
                target: "spatialcoding::frame",
                total_ms = ms(slow.total),
                threshold_ms = self.threshold.map(ms),
                suppressed = slow.suppressed,
                nodes,
                edges,
                parts = %parts,
                "slow frame"
            );
        }
        if let Some(s) = summary {
            let memory = memory();
            tracing::info!(
                target: "spatialcoding::frame",
                frames = s.frames,
                slow = s.slow,
                p50_ms = ms(s.p50),
                p95_ms = ms(s.p95),
                max_ms = ms(s.max),
                over_s = s.over.as_secs(),
                nodes,
                edges,
                rss_mb = memory.map(|m| m.rss_mb()),
                rss_peak_mb = memory.map(|m| m.peak_mb()),
                "frame times"
            );
        }
    }
}

/// When the frame now running began, in nanoseconds since [`clock_base`]
/// (at least 1); 0 between frames. Written by [`FrameWatch`], read by the
/// watchdog.
static FRAME_STARTED: AtomicU64 = AtomicU64::new(0);
/// Frames begun so far: tells one long frame from the next.
static FRAME_COUNT: AtomicU64 = AtomicU64::new(0);
/// The last frame the watchdog reported stuck, so its end is logged too.
static STUCK_REPORTED: AtomicU64 = AtomicU64::new(0);

fn clock_base() -> Instant {
    static BASE: OnceLock<Instant> = OnceLock::new();
    *BASE.get_or_init(Instant::now)
}

fn since_base(now: Instant) -> u64 {
    (now.saturating_duration_since(clock_base()).as_nanos() as u64).max(1)
}

/// When a frame that has not ended is reported: once it has been open for
/// the limit (`SPATIALCODING_STUCK_FRAME_MS`, default 3 s, `0` off), then
/// every [`Self::REPEAT`] while it stays open, as an error from
/// [`Self::SEVERE`].
pub struct StuckWatch {
    after: Option<Duration>,
    frame: u64,
    next: Duration,
}

/// A frame still open when the watchdog looked.
#[derive(Debug, PartialEq)]
pub struct Stuck {
    pub frame: u64,
    pub open_for: Duration,
    pub severe: bool,
}

impl StuckWatch {
    pub const DEFAULT_AFTER: Duration = Duration::from_secs(3);
    pub const REPEAT: Duration = Duration::from_secs(10);
    pub const SEVERE: Duration = Duration::from_secs(30);
    /// How often the watchdog looks.
    const POLL: Duration = Duration::from_millis(250);

    pub fn new(after: Option<Duration>) -> Self {
        Self {
            after,
            frame: 0,
            next: after.unwrap_or_default(),
        }
    }

    pub fn from_env() -> Self {
        Self::new(millis_from(
            std::env::var("SPATIALCODING_STUCK_FRAME_MS").ok(),
            Self::DEFAULT_AFTER,
        ))
    }

    /// Frame `frame` has been open for `open_for` (`None`: no frame is
    /// running). Returns the report due now, if any.
    pub fn check(&mut self, frame: u64, open_for: Option<Duration>) -> Option<Stuck> {
        let after = self.after?;
        let open_for = open_for?;
        if frame != self.frame {
            self.frame = frame;
            self.next = after;
        }
        if open_for < self.next {
            return None;
        }
        while self.next <= open_for {
            self.next += Self::REPEAT;
        }
        Some(Stuck {
            frame,
            open_for,
            severe: open_for >= Self::SEVERE,
        })
    }
}

/// Starts the `frame-watchdog` thread, which reports a frame that has not
/// ended with the probe's part still running. Another thread's backtrace
/// cannot be taken in stable Rust, so the part is what places the hang.
fn spawn_watchdog(mut watch: StuckWatch) {
    if watch.after.is_none() {
        return;
    }
    let spawned = std::thread::Builder::new().name("frame-watchdog".into()).spawn(move || {
        loop {
            std::thread::sleep(StuckWatch::POLL);
            let frame = FRAME_COUNT.load(Ordering::Relaxed);
            let started = FRAME_STARTED.load(Ordering::Relaxed);
            let open_for = (started != 0).then(|| Duration::from_nanos(since_base(Instant::now()).saturating_sub(started)));
            let Some(stuck) = watch.check(frame, open_for) else { continue };
            STUCK_REPORTED.store(stuck.frame, Ordering::Relaxed);
            let part = crate::probe::open_part();
            let open_s = (stuck.open_for.as_secs_f64() * 10.0).round() / 10.0;
            if stuck.severe {
                tracing::error!(target: "spatialcoding::frame", frame = stuck.frame, open_s, part, "frame stuck");
            } else {
                tracing::warn!(target: "spatialcoding::frame", frame = stuck.frame, open_s, part, "frame stuck");
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "no frame watchdog");
    }
}

/// The memory of this process.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Memory {
    /// Resident now, in KiB.
    pub rss_kib: u64,
    /// The most it has been resident, in KiB.
    pub peak_kib: u64,
}

impl Memory {
    pub fn rss_mb(self) -> f64 {
        (self.rss_kib as f64 / 1024.0).round()
    }

    pub fn peak_mb(self) -> f64 {
        (self.peak_kib as f64 / 1024.0).round()
    }
}

/// This process's memory, from `/proc/self/status` (Linux only).
pub fn memory() -> Option<Memory> {
    parse_status(&std::fs::read_to_string("/proc/self/status").ok()?)
}

/// `VmRSS` and `VmHWM` of a `/proc/<pid>/status` text.
fn parse_status(status: &str) -> Option<Memory> {
    let field = |name: &str| {
        status.lines().find_map(|line| {
            line.strip_prefix(name)?
                .strip_prefix(':')?
                .trim()
                .strip_suffix("kB")?
                .trim()
                .parse()
                .ok()
        })
    };
    Some(Memory {
        rss_kib: field("VmRSS")?,
        peak_kib: field("VmHWM")?,
    })
}

/// Logs the machine a GUI run is on, so a slow frame can be read against it:
/// the OpenGL renderer, vendor and version, the system, the session type
/// (Wayland or X11), the scale, the cores and the memory at start.
pub fn log_environment(cc: &eframe::CreationContext<'_>) {
    use eframe::glow::HasContext;
    let gl = cc.gl.as_ref().map(|gl| {
        // SAFETY: plain `glGetString` queries on the context eframe made current.
        unsafe {
            (
                gl.get_parameter_string(eframe::glow::RENDERER),
                gl.get_parameter_string(eframe::glow::VENDOR),
                gl.get_parameter_string(eframe::glow::VERSION),
            )
        }
    });
    let (renderer, vendor, version) = match gl {
        Some((renderer, vendor, version)) => (Some(renderer), Some(vendor), Some(version)),
        None => (None, None, None),
    };
    let memory = memory();
    tracing::info!(
        gl_renderer = renderer,
        gl_vendor = vendor,
        gl_version = version,
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
        kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .ok()
            .map(|k| k.trim().to_string()),
        session = std::env::var("XDG_SESSION_TYPE").ok(),
        scale = cc.egui_ctx.pixels_per_point(),
        cores = std::thread::available_parallelism().map(|n| n.get()).ok(),
        rss_mb = memory.map(|m| m.rss_mb()),
        "environment"
    );
}

/// Runs `work` with every event and closed span, at every level, written as
/// JSON lines to the text returned beside its result (this thread only).
///
/// Tests run in parallel, and tracing caches for each log point whether any
/// subscriber wants it, the first time any thread reaches it. While a single
/// subscriber is registered, tracing-core works that out from the reaching
/// thread's own subscriber only, so a test thread without one would cache
/// "never" for a point this capture is about to log, and the capture would
/// miss it (TASK-160). A second subscriber, kept registered for the whole
/// run, makes tracing ask every registered subscriber instead; it records
/// nothing.
#[cfg(test)]
pub(crate) fn capture<R>(work: impl FnOnce() -> R) -> (R, String) {
    use std::sync::{Arc, Mutex, OnceLock};

    static ALWAYS_REGISTERED: OnceLock<tracing::Dispatch> = OnceLock::new();
    ALWAYS_REGISTERED
        .get_or_init(|| tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default()));

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let buffer = Buffer::default();
    let writer = buffer.clone();
    let subscriber = fmt::fmt()
        .json()
        .with_max_level(tracing::Level::TRACE)
        .with_span_events(FmtSpan::CLOSE)
        .with_current_span(true)
        .with_span_list(false)
        .with_writer(move || writer.clone())
        .finish();
    let result = tracing::subscriber::with_default(subscriber, work);
    let text = String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap();
    (result, text)
}

fn threshold_from(value: Option<String>, debug: bool) -> Option<Duration> {
    millis_from(value, Duration::from_millis(if debug { 200 } else { 50 }))
}

/// Milliseconds from an environment variable: `0` is off (`None`), anything
/// that is not a number is `default`.
fn millis_from(value: Option<String>, default: Duration) -> Option<Duration> {
    match value.as_deref().map(str::trim).map(str::parse::<u64>) {
        Some(Ok(0)) => None,
        Some(Ok(millis)) => Some(Duration::from_millis(millis)),
        _ => Some(default),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars<'a>(set: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |name| {
            set.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsString::from(value))
        }
    }

    #[test]
    fn the_log_dir_is_the_override_else_the_xdg_state_dir_else_the_home_one() {
        let all = [
            ("SPATIALCODING_LOG_DIR", "/logs"),
            ("XDG_STATE_HOME", "/state"),
            ("HOME", "/home/u"),
        ];
        assert_eq!(log_dir_from(vars(&all)), Some(PathBuf::from("/logs")));
        assert_eq!(
            log_dir_from(vars(&all[1..])),
            Some(PathBuf::from("/state/spatial/logs"))
        );
        assert_eq!(
            log_dir_from(vars(&all[2..])),
            Some(PathBuf::from("/home/u/.local/state/spatial/logs"))
        );
        assert_eq!(
            log_dir_from(vars(&[("XDG_STATE_HOME", ""), ("HOME", "/h")])),
            Some(PathBuf::from("/h/.local/state/spatial/logs"))
        );
        assert_eq!(log_dir_from(vars(&[])), None);
    }

    #[test]
    fn every_run_has_its_own_file_named_after_its_start() {
        assert_eq!(
            run_file_name(Mode::App, 0, 7),
            "app-19700101-000000-7.jsonl"
        );
        // 2026-12-01 12:42:30 UTC.
        assert_eq!(
            run_file_name(Mode::Mcp, 1_796_128_950, 4242),
            "mcp-20261201-124230-4242.jsonl"
        );
        // A leap day.
        assert_eq!(
            run_file_name(Mode::App, 1_709_208_000, 1),
            "app-20240229-120000-1.jsonl"
        );
    }

    #[test]
    fn only_the_newest_runs_of_a_mode_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let names = [
            "app-20261201-100000-1.jsonl",
            "app-20261201-110000-2.jsonl",
            "app-20261201-120000-3.jsonl",
            "mcp-20261201-090000-4.jsonl",
            "app.2026-11-30.jsonl",
        ];
        for name in names {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        prune(dir.path(), Mode::App, 2);
        let mut left: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "app-20261201-110000-2.jsonl",
                "app-20261201-120000-3.jsonl",
                "app.2026-11-30.jsonl",
                "mcp-20261201-090000-4.jsonl"
            ]
        );
    }

    #[test]
    fn the_file_filter_defaults_and_can_be_turned_off() {
        assert_eq!(file_filter_from(None).as_deref(), Some(DEFAULT_FILE_FILTER));
        assert_eq!(
            file_filter_from(Some(" ".into())).as_deref(),
            Some(DEFAULT_FILE_FILTER)
        );
        assert_eq!(file_filter_from(Some("OFF".into())), None);
        assert_eq!(
            file_filter_from(Some("spatialcoding=trace".into())).as_deref(),
            Some("spatialcoding=trace")
        );
    }

    #[test]
    fn the_slow_frame_threshold_comes_from_the_env_or_the_build() {
        assert_eq!(threshold_from(None, false), Some(Duration::from_millis(50)));
        assert_eq!(threshold_from(None, true), Some(Duration::from_millis(200)));
        assert_eq!(
            threshold_from(Some("16".into()), true),
            Some(Duration::from_millis(16))
        );
        assert_eq!(threshold_from(Some("0".into()), false), None);
        assert_eq!(
            threshold_from(Some("fast".into()), false),
            Some(Duration::from_millis(50))
        );
    }

    #[test]
    fn a_panic_message_is_its_text() {
        assert_eq!(panic_message(&"boom"), "boom");
        assert_eq!(panic_message(&String::from("index 3")), "index 3");
        assert_eq!(panic_message(&42_u8), "<a value that is not text>");
    }

    #[test]
    fn a_panic_is_logged_with_its_thread_place_message_and_backtrace() {
        let (_, log) = capture(|| {
            install_panic_hook();
            let caught = std::panic::catch_unwind(|| panic!("the canvas is {} px wide", -3));
            // Back to the default hook; the panics of other cases print as before.
            drop(std::panic::take_hook());
            assert!(caught.is_err());
        });
        let line = log
            .lines()
            .find(|line| line.contains("spatialcoding::panic"))
            .unwrap_or_else(|| panic!("no panic in:\n{log}"));
        assert!(line.contains(r#""level":"ERROR""#), "{line}");
        assert!(line.contains("panic: the canvas is -3 px wide"), "{line}");
        assert!(
            line.contains("src/telemetry.rs:"),
            "where it panicked: {line}"
        );
        assert!(line.contains(r#""thread":"telemetry::tests::"#), "{line}");
        assert!(line.contains(r#""backtrace":"#), "{line}");
    }

    #[test]
    fn a_slow_frame_is_reported_at_most_once_a_second_with_its_parts_slowest_first() {
        let ms = Duration::from_millis;
        let mut watch = FrameWatch::new(Some(ms(50)));
        let t0 = Instant::now();
        let parts = [("edges", ms(10)), ("nodes", ms(45))];
        assert_eq!(watch.observe(t0, ms(10), &parts).0, None, "a fast frame");
        let first = watch.observe(t0, ms(60), &parts).0.expect("a slow frame");
        assert_eq!(first.parts, [("nodes", ms(45)), ("edges", ms(10))]);
        assert_eq!(first.suppressed, 0);
        assert_eq!(
            watch.observe(t0 + ms(500), ms(70), &parts).0,
            None,
            "within the second"
        );
        assert_eq!(watch.observe(t0 + ms(600), ms(70), &parts).0, None);
        let next = watch
            .observe(t0 + ms(1000), ms(80), &[])
            .0
            .expect("a second later");
        assert_eq!(next.suppressed, 2, "the frames held back are counted");
        assert!(
            FrameWatch::new(None)
                .observe(t0, ms(900), &parts)
                .0
                .is_none(),
            "no threshold, no warning"
        );
    }

    #[test]
    fn the_summary_of_frame_times_comes_once_a_window() {
        let ms = Duration::from_millis;
        let mut watch = FrameWatch::new(Some(ms(50)));
        let t0 = Instant::now();
        for i in 1..=99 {
            assert!(watch.observe(t0 + ms(i - 1), ms(i), &[]).1.is_none());
        }
        let summary = watch
            .observe(t0 + FrameWatch::SUMMARY_EVERY, ms(100), &[])
            .1
            .expect("a minute passed");
        assert_eq!(summary.frames, 100);
        assert_eq!(summary.slow, 51, "frames of 50 ms and more");
        assert_eq!(
            (summary.p50, summary.p95, summary.max),
            (ms(51), ms(95), ms(100))
        );
        assert!(
            watch
                .observe(t0 + FrameWatch::SUMMARY_EVERY + ms(1), ms(1), &[])
                .1
                .is_none(),
            "a new window"
        );
    }

    #[test]
    fn a_stuck_frame_is_reported_at_the_limit_then_every_ten_seconds() {
        let mut watch = StuckWatch::new(Some(Duration::from_secs(3)));
        let secs = Duration::from_secs;
        assert_eq!(watch.check(1, None), None, "no frame running");
        assert_eq!(watch.check(1, Some(secs(2))), None, "under the limit");
        let first = watch.check(1, Some(secs(3))).expect("at the limit");
        assert_eq!((first.frame, first.severe), (1, false));
        assert_eq!(watch.check(1, Some(secs(4))), None, "once until the repeat");
        assert!(
            watch.check(1, Some(secs(13))).is_some(),
            "ten seconds later"
        );
        assert_eq!(watch.check(1, Some(secs(14))), None);
        assert!(
            watch.check(1, Some(secs(33))).expect("again").severe,
            "an error from 30 s"
        );
        assert_eq!(
            watch.check(2, Some(secs(1))),
            None,
            "a new frame starts over"
        );
        assert!(watch.check(2, Some(secs(3))).is_some());
    }

    #[test]
    fn a_stuck_frame_is_not_watched_when_the_limit_is_zero() {
        let mut watch = StuckWatch::new(millis_from(Some("0".into()), StuckWatch::DEFAULT_AFTER));
        assert_eq!(watch.check(1, Some(Duration::from_secs(60))), None);
        assert_eq!(
            millis_from(None, StuckWatch::DEFAULT_AFTER),
            Some(StuckWatch::DEFAULT_AFTER)
        );
        assert_eq!(
            millis_from(Some("1500".into()), StuckWatch::DEFAULT_AFTER),
            Some(Duration::from_millis(1500))
        );
    }

    #[test]
    fn the_memory_is_read_from_the_status_text() {
        let status =
            "Name:\tspatialcoding\nVmHWM:\t  412340 kB\nVmRSS:\t  204800 kB\nThreads:\t12\n";
        let parsed = parse_status(status).expect("both fields");
        assert_eq!(
            parsed,
            Memory {
                rss_kib: 204_800,
                peak_kib: 412_340
            }
        );
        assert_eq!((parsed.rss_mb(), parsed.peak_mb()), (200.0, 403.0));
        assert_eq!(parse_status("VmRSS:\t1 kB\n"), None, "no peak");
        if cfg!(target_os = "linux") {
            assert!(memory().is_some_and(|m| m.rss_kib > 0 && m.peak_kib >= m.rss_kib));
        }
    }

    /// One log point, reached here for the first time in the process.
    fn first_reached_here() {
        tracing::info!("first reached here");
    }

    #[test]
    fn a_capture_sees_a_log_point_another_thread_reaches_first_while_it_runs() {
        use std::sync::mpsc;
        let (started, wait_started) = mpsc::channel();
        let (reached, wait_reached) = mpsc::channel::<()>();
        let other = std::thread::spawn(move || {
            wait_started.recv().unwrap();
            // A thread with no subscriber of its own reaches the point first.
            first_reached_here();
            reached.send(()).unwrap();
        });
        let ((), log) = capture(|| {
            started.send(()).unwrap();
            wait_reached.recv().unwrap();
            first_reached_here();
        });
        other.join().unwrap();
        assert!(
            log.contains("first reached here"),
            "the capture missed its own event: {log:?}"
        );
    }
}
