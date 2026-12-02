//! Shared configuration, database access and error types for HydroKZ.

pub mod config;
pub mod db;
pub mod error;

pub use config::Config;
pub use error::{Error, Result};
