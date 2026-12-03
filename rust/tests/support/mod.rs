//! Shared helpers for the integration tests.
//!
//! Every shared scenario runs on the clink emulator ([`MemoryClink`]) and,
//! when clink 5.x is installed, on a real clink with a database in a
//! temporary directory. Without clink the clink runs are skipped with a
//! warning; `LINKS_CLIENT_REQUIRE_CLINK=1` (set in CI) makes a missing or
//! outdated clink fail instead.
//!
//! clink runs take a lock, so only one clink process runs at a time.
#![allow(dead_code)]

use std::fmt;
use std::future::Future;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use links_client::services::{ClinkRunner, MemoryClink};
use links_client::{Link, LinkDBService};
use tempfile::TempDir;

/// The first clink major version that keeps names with digits intact.
const MIN_MAJOR: u32 = 5;

/// Where a scenario runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// The in-memory clink emulator
    Emulator,
    /// The clink executable
    Clink,
}

impl fmt::Display for Backend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Emulator => f.write_str("emulated clink"),
            Self::Clink => write!(f, "clink {}", clink_version().unwrap_or("(not installed)")),
        }
    }
}

fn detect_clink() -> Result<String, String> {
    let mut command = Command::new("clink");
    command.arg("--version");
    if let Some(path) = ClinkRunner::search_path() {
        command.env("PATH", path);
    }
    let output = command
        .output()
        .map_err(|error| format!("clink is not installed ({error})"))?;
    if !output.status.success() {
        return Err(format!("clink --version exited with {}", output.status));
    }
    let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let major = version
        .split('.')
        .next()
        .and_then(|major| major.parse::<u32>().ok());
    match major {
        Some(major) if major >= MIN_MAJOR => Ok(version),
        _ => Err(format!(
            "clink {version} is older than {MIN_MAJOR}.0 (2.x corrupts names with digits)"
        )),
    }
}

/// The clink version, or None when clink 5.x is not available.
///
/// Panics when `LINKS_CLIENT_REQUIRE_CLINK=1` and clink is not available.
pub fn clink_version() -> Option<&'static str> {
    static CLINK: OnceLock<Result<String, String>> = OnceLock::new();
    static WARNED: OnceLock<()> = OnceLock::new();
    match CLINK.get_or_init(detect_clink) {
        Ok(version) => Some(version),
        Err(reason) => {
            let required =
                std::env::var("LINKS_CLIENT_REQUIRE_CLINK").is_ok_and(|value| value == "1");
            assert!(!required, "LINKS_CLIENT_REQUIRE_CLINK=1 but {reason}");
            WARNED.get_or_init(|| {
                // Straight to stderr: the test harness captures eprintln!
                let _ = writeln!(
                    std::io::stderr(),
                    "warning: {reason}: skipping the clink runs (dotnet tool install --global clink)"
                );
            });
            None
        }
    }
}

/// The backends to run on: the emulator, and clink when it is available.
pub fn backends() -> Vec<Backend> {
    let mut backends = vec![Backend::Emulator];
    if clink_version().is_some() {
        backends.push(Backend::Clink);
    }
    backends
}

/// A temporary directory for one scenario on one backend.
pub struct Fixture {
    /// Where the scenario runs
    pub backend: Backend,
    dir: TempDir,
    memory: Arc<MemoryClink>,
}

impl Fixture {
    fn new(backend: Backend) -> Self {
        Self {
            backend,
            dir: tempfile::Builder::new()
                .prefix("links-client-")
                .tempdir()
                .expect("temporary directory"),
            memory: Arc::new(MemoryClink::new()),
        }
    }

    /// The temporary directory.
    pub fn dir(&self) -> &Path {
        self.dir.path()
    }

    /// A path in the temporary directory.
    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// The link database `name` in the temporary directory. On the emulator
    /// all databases of a fixture share one emulator, as they share clink.
    pub fn db(&self, name: &str) -> LinkDBService {
        let db = LinkDBService::new(Some(self.path(name)));
        match self.backend {
            Backend::Emulator => db.with_runner(self.memory.clone()),
            Backend::Clink => db,
        }
    }
}

/// Run `scenario` on the emulator, then on clink when it is available.
pub fn on_each_backend<F, Fut>(scenario: F)
where
    F: Fn(Fixture) -> Fut,
    Fut: Future<Output = ()>,
{
    for backend in backends() {
        run_on(backend, &scenario);
    }
}

/// Run `scenario` on the emulator only.
pub fn on_emulator<F, Fut>(scenario: F)
where
    F: Fn(Fixture) -> Fut,
    Fut: Future<Output = ()>,
{
    run_on(Backend::Emulator, &scenario);
}

fn run_on<F, Fut>(backend: Backend, scenario: &F)
where
    F: Fn(Fixture) -> Fut,
    Fut: Future<Output = ()>,
{
    static CLINK_LOCK: Mutex<()> = Mutex::new(());
    // A scenario that failed on clink poisons the lock; the next one may still run
    let _guard = (backend == Backend::Clink)
        .then(|| CLINK_LOCK.lock().unwrap_or_else(PoisonError::into_inner));
    // Shown with the output of a failing test
    println!("--- on {backend}");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    runtime.block_on(scenario(Fixture::new(backend)));
}

/// Links sorted by their text, for comparisons that ignore order.
pub fn sorted(links: impl IntoIterator<Item = Link>) -> Vec<Link> {
    let mut links: Vec<Link> = links.into_iter().collect();
    links.sort_by_cached_key(ToString::to_string);
    links
}

/// The ids of links as text, sorted.
pub fn sorted_ids(links: impl IntoIterator<Item = Link>) -> Vec<String> {
    let mut ids: Vec<String> = links.into_iter().map(|link| link.id.to_string()).collect();
    ids.sort();
    ids
}
