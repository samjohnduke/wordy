//! wordy-doc: the Loro document model for a Wordy project.
//!
//! Everything stored lives in one `LoroDoc`. This crate owns the schema, typed
//! accessors over it, and save/load. Nothing here knows about the UI.

pub mod comments;
pub mod diff;
pub mod marks;
pub mod mentions;
pub mod node;
pub mod pages;
pub mod paragraphs;
pub mod project;
pub mod renames;
pub mod schema;
pub mod storage;
pub mod templates;
pub mod versions;

pub use chrono;
pub use comments::{Comment, Comments};
pub use diff::{Diff, DiffSpan, DiffStats};
pub use loro;
pub use loro::TreeID;
pub use mentions::{is_letter, EntityNames, Matcher, Mention};
pub use node::{safe_to_open, Attachment, Node, NodeKind, Place, Relation, Space};
pub use paragraphs::{count_words, Block, Highlight, Marks, Paragraph, Paragraphs, Run};
pub use project::Project;
pub use project::{BULK_ORIGIN, META_ORIGIN};
pub use renames::Rename;
pub use versions::Version;
