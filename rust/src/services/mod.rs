//! Service modules for the Links Client library

pub mod auth_storage_service;
pub mod clink;
mod data_files;
pub mod link_db_service;
pub mod memory_clink;
pub mod menu_storage_service;

pub use auth_storage_service::{
    AuthStatistics, AuthStorageError, AuthStorageService, EntityCount,
};
pub use clink::{ClinkRunner, QueryOptions, QueryRunner};
pub use link_db_service::LinkDBService;
pub use memory_clink::MemoryClink;
pub use menu_storage_service::{
    read_menu_graph, MenuEntry, MenuGraph, MenuStatistics, MenuStorageError, MenuStorageService,
};
