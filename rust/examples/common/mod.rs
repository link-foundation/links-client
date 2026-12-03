//! Shared by the examples: a temporary directory for the databases and data
//! files, and link databases that run on clink 5.x.
//!
//! Without clink 5.x the examples fall back to the in-memory clink emulator
//! and say so. `LINKS_CLIENT_REQUIRE_CLINK=1` makes a missing clink an error
//! instead. Install clink with `dotnet tool install --global clink`.
#![allow(dead_code)]

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use links_client::services::{ClinkRunner, MemoryClink};
use links_client::{Link, LinkDBService};
use tempfile::TempDir;

/// The first clink major version that keeps names with digits intact.
const MIN_MAJOR: u32 = 5;

/// The clink version when clink 5.x is installed.
fn clink_version() -> Result<String, String> {
    let mut command = Command::new("clink");
    command.arg("--version");
    if let Some(path) = ClinkRunner::search_path() {
        command.env("PATH", path);
    }
    let output = command
        .output()
        .map_err(|error| format!("clink is not installed ({error})"))?;
    let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let major = version
        .split('.')
        .next()
        .and_then(|major| major.parse::<u32>().ok());
    match major {
        Some(major) if output.status.success() && major >= MIN_MAJOR => Ok(version),
        _ => Err(format!("clink {version} is not 5.x")),
    }
}

/// A temporary directory, removed when the example ends.
pub struct Example {
    dir: TempDir,
    /// The emulator, when clink is not installed
    emulator: Option<Arc<MemoryClink>>,
}

impl Example {
    /// A temporary directory named `links-client-<name>-…`.
    pub fn new(name: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let dir = tempfile::Builder::new()
            .prefix(&format!("links-client-{name}-"))
            .tempdir()?;
        let emulator = match clink_version() {
            Ok(version) => {
                println!("(clink {version}, databases in {})\n", dir.path().display());
                None
            }
            Err(reason) => {
                if std::env::var("LINKS_CLIENT_REQUIRE_CLINK").is_ok_and(|value| value == "1") {
                    return Err(format!("LINKS_CLIENT_REQUIRE_CLINK=1 but {reason}").into());
                }
                println!(
                    "({reason}: running on the in-memory clink emulator; \
                     install clink with `dotnet tool install --global clink`)\n"
                );
                Some(Arc::new(MemoryClink::new()))
            }
        };
        Ok(Self { dir, emulator })
    }

    /// A path in the temporary directory.
    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// The link database `name` in the temporary directory.
    pub fn db(&self, name: &str) -> LinkDBService {
        let db = LinkDBService::new(Some(self.path(name)));
        match &self.emulator {
            Some(emulator) => db.with_runner(emulator.clone()),
            None => db,
        }
    }
}

/// Links as text, separated by spaces.
pub fn show<'a>(links: impl IntoIterator<Item = &'a Link>) -> String {
    links
        .into_iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" ")
}
