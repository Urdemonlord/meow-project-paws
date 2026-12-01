//! Shared constants for the Leptos pages.
//!
//! The FigCraft seed records (members, agents) live in
//! `paws_core::seed` and are re-exported here so page code keeps
//! importing them from `crate::data`. User content (projects,
//! rooms, tasks, documents, ...) is NOT here: it lives in the
//! store, which starts empty in Phase 10. The dashboard sample
//! consts (KPI, Continue Working, My Focus, Activity) were deleted
//! in Phase 10; the Dashboard reads live data from the store now.

pub use paws_core::seed::MEMBERS;

pub const WORKSPACE_NAME: &str = "Meow Labs";
