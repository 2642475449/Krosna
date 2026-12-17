pub mod ai;
pub mod branch;
pub mod clone;
pub mod commit;
pub mod conflict;
pub mod diff;
mod diff_range;
pub mod error;
pub mod graph;
pub mod ignore;
#[cfg(windows)]
pub(crate) mod line_blame;
mod preview;
mod process;
pub mod remote;
pub mod status;
pub mod types;
pub mod utils;
pub mod watcher;
pub mod workflow;

// Re-export commands
pub use ai::*;
pub use branch::*;
pub use clone::*;
pub use commit::*;
pub use conflict::*;
pub use diff::*;
pub use diff_range::*;
pub use graph::*;
pub use ignore::*;
pub use remote::*;
pub use status::*;
pub use watcher::*;
pub use workflow::*;

// Re-export watcher
pub use watcher::GitWatcher;
