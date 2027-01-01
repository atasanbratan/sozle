//! sözle without an operating system: languages, recognition, words, settings and history. Shared by every platform.

pub mod engine;
pub mod packs;
mod service;
pub mod store;
pub mod text;
pub mod tr;
pub mod wav;

pub use engine::{Engine, RATE, Request, Transcript};
pub use service::Written;
pub use store::{Entry, Mode, Settings, Store, Theme, Word};
