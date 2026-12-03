//! Links Client - Rust client library for link-cli (Links Theory database)
#![allow(clippy::fn_params_excessive_bools)]
#![allow(clippy::must_use_candidate)]
#![allow(clippy::use_self)]
#![allow(clippy::doc_markdown)]
#![allow(clippy::missing_errors_doc)]
#![allow(clippy::missing_panics_doc)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::uninlined_format_args)]

pub mod api;
pub mod js_json;
pub mod references;
pub mod services;
pub mod types;
pub mod utils;

/// The code blocks of README.md, compiled (and run unless marked `no_run`)
/// by `cargo test --doc`.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeDoctests;

pub use api::{ILinks, ILinksError, LinkConstants, Nested, RecursiveLinks, RecursiveLinksError};
pub use references::{Link, LinkChange, Reference};
pub use services::auth_storage_service::{
    AuthStatistics, AuthStorageError, AuthStorageService, EntityCount,
};
pub use services::link_db_service::{LinkDBError, LinkDBService, LinkFilter, NewLink};
pub use services::menu_storage_service::{
    read_menu_graph, MenuEntry, MenuGraph, MenuStatistics, MenuStorageError, MenuStorageService,
};
