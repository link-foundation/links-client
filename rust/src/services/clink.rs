//! Running clink queries.
//!
//! [`LinkDBService`](crate::LinkDBService) sends every query through a
//! [`QueryRunner`]. [`ClinkRunner`] starts the clink executable;
//! [`MemoryClink`](crate::services::memory_clink::MemoryClink) emulates clink
//! 5.x in memory for tests.

use std::ffi::OsString;
use std::future::Future;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use tracing::{debug, error, warn};

use crate::services::link_db_service::LinkDBError;

/// Future returned by [`QueryRunner::run`].
pub type QueryFuture<'a> = Pin<Box<dyn Future<Output = Result<String, LinkDBError>> + Send + 'a>>;

/// Flags of a clink query.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct QueryOptions {
    /// Print the database before the query (`--before`)
    pub before: bool,
    /// Print the changes the query made or matched (`--changes`)
    pub changes: bool,
    /// Print the database after the query (`--after`)
    pub after: bool,
    /// Print clink's trace (`--trace`)
    pub trace: bool,
    /// Create missing references as points (`--auto-create-missing-references`)
    pub auto_create_missing_references: bool,
}

impl QueryOptions {
    /// Options that print the changes.
    pub const fn changes() -> Self {
        Self {
            before: false,
            changes: true,
            after: false,
            trace: false,
            auto_create_missing_references: false,
        }
    }

    /// Options that print the database after the query.
    pub const fn after() -> Self {
        Self {
            before: false,
            changes: false,
            after: true,
            trace: false,
            auto_create_missing_references: false,
        }
    }

    /// The same options with `--auto-create-missing-references` set or cleared.
    #[must_use]
    pub const fn auto_create(mut self, enabled: bool) -> Self {
        self.auto_create_missing_references = enabled;
        self
    }

    /// The command line flags for these options.
    pub fn flags(&self) -> Vec<&'static str> {
        let mut flags = Vec::new();
        if self.before {
            flags.push("--before");
        }
        if self.changes {
            flags.push("--changes");
        }
        if self.after {
            flags.push("--after");
        }
        if self.trace {
            flags.push("--trace");
        }
        if self.auto_create_missing_references {
            flags.push("--auto-create-missing-references");
        }
        flags
    }
}

/// Something that runs clink queries against a database.
pub trait QueryRunner: Send + Sync {
    /// Run `query` against the database `db` and return the trimmed output.
    fn run<'a>(&'a self, db: &'a Path, query: &'a str, options: QueryOptions) -> QueryFuture<'a>;

    /// Forget a database that was removed (used by in-memory runners).
    fn forget(&self, _db: &Path) {}

    /// Whether databases are files on disk (false for in-memory runners,
    /// so removing a database never touches the file system).
    fn stores_files(&self) -> bool {
        true
    }
}

/// Runs the clink executable, `clink <query> --db <db> [flags]`.
#[derive(Debug, Clone)]
pub struct ClinkRunner {
    program: PathBuf,
}

impl Default for ClinkRunner {
    fn default() -> Self {
        Self::new("clink")
    }
}

impl ClinkRunner {
    /// A runner for the given clink executable.
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
        }
    }

    /// The clink executable.
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// `PATH` with `~/.dotnet/tools` (where `dotnet tool install` puts clink) first.
    pub fn search_path() -> Option<OsString> {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
        let mut paths: Vec<PathBuf> = Vec::new();
        if let Some(home) = home {
            paths.push(Path::new(&home).join(".dotnet").join("tools"));
        }
        if let Some(path) = std::env::var_os("PATH") {
            paths.extend(std::env::split_paths(&path));
        }
        std::env::join_paths(paths).ok()
    }

    async fn execute(
        &self,
        db: &Path,
        query: &str,
        options: QueryOptions,
    ) -> Result<String, LinkDBError> {
        let mut command = tokio::process::Command::new(&self.program);
        command.arg(query).arg("--db").arg(db).args(options.flags());
        if let Some(path) = Self::search_path() {
            command.env("PATH", path);
        }
        debug!(program = %self.program.display(), query, ?options, "Executing clink command");
        let output = command.output().await.map_err(|err| {
            if err.kind() == ErrorKind::NotFound {
                error!("clink command not found - link-cli may not be installed");
                LinkDBError::ClinkNotFound
            } else {
                LinkDBError::IoError(err)
            }
        })?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !output.status.success() {
            let detail = [stderr.trim(), stdout.trim()]
                .into_iter()
                .find(|text| !text.is_empty())
                .map_or_else(
                    || format!("clink exited with {}", output.status),
                    str::to_string,
                );
            error!(error = %detail, query, "Failed to execute clink command");
            return Err(LinkDBError::QueryFailed(detail));
        }
        if !stderr.trim().is_empty() {
            warn!(stderr = %stderr.trim(), "clink command produced stderr output");
        }
        Ok(stdout.trim().to_string())
    }
}

impl QueryRunner for ClinkRunner {
    fn run<'a>(&'a self, db: &'a Path, query: &'a str, options: QueryOptions) -> QueryFuture<'a> {
        Box::pin(self.execute(db, query, options))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_follow_the_options() {
        let options = QueryOptions {
            before: true,
            changes: true,
            after: true,
            trace: true,
            auto_create_missing_references: true,
        };
        assert_eq!(
            options.flags(),
            vec![
                "--before",
                "--changes",
                "--after",
                "--trace",
                "--auto-create-missing-references"
            ]
        );
        assert_eq!(QueryOptions::default().flags(), Vec::<&str>::new());
        assert_eq!(QueryOptions::changes().auto_create(true).flags().len(), 2);
    }

    #[tokio::test]
    async fn missing_executable_is_reported() {
        let runner = ClinkRunner::new("clink-that-does-not-exist-4f1c");
        let error = runner
            .run(Path::new("x.links"), "()", QueryOptions::default())
            .await
            .unwrap_err();
        assert!(matches!(error, LinkDBError::ClinkNotFound));
        assert_eq!(
            error.to_string(),
            "LinkDB not available: clink command not found. Please install link-cli."
        );
    }
}
