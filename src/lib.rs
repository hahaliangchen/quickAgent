#![recursion_limit = "512"]

mod cli;
mod embedded;
mod resources;
mod index;
mod media;
pub mod memory_trim;
pub mod session_metrics;
pub mod platform;
#[doc(hidden)]
pub mod plugin_host;
mod model;
mod context;
mod tools;
mod runtime;
mod server;

pub use cli::run_cli;
pub use server::builtin_plugins::studio3d;
pub use embedded::{EmbeddedKernel, EmbeddedKernelOptions, TaskEventStream};
pub use server::agent_service::{HttpEvent as TaskEvent, TaskEventsPage};
