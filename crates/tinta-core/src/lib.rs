//! Tinta core: the book domain model and the phased conversion pipeline.
//!
//! This crate is pure domain logic: no file, network or device IO.

pub mod language;
pub mod model;
pub mod phases;
pub mod pipeline;
pub mod typography;

pub use model::{note_call, note_index, Block, Book, Chapter, Metadata, Note, Part, Series};
pub use pipeline::{Phase, PhaseError, Pipeline, PipelineError, Progress, ProgressSink};
