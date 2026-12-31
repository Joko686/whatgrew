//! `whatgrew` answers one question: what filled up my disk since last time?
//!
//! The flow is [`scan`] a folder, store it as a [`snapshot`], [`diff`] it with
//! an earlier one and print the [`report`]. Scanned data is only ever read.

pub mod app;
pub mod cause;
pub mod cli;
pub mod diff;
pub mod error;
mod interrupt;
pub mod model;
pub mod report;
pub mod scan;
pub mod since;
pub mod snapshot;
pub mod tui;
pub mod units;

pub use error::{Error, Result};
