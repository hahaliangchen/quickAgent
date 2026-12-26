//! In-process Pure-CPU HermitCrab Incremental Memory Engine (`qa-hermitcrab`).
//!
//! Embedded directly inside QuickAgent (`codex-workspace-mcp`) — zero child processes,
//! zero external `.exe`, zero Python, zero network ports.

pub mod code_vectors;
pub mod math64;
pub mod memory_engine;
pub mod sync;

pub use code_vectors::{BoundBlueprintRef, CodeSymbolHit, CodeVectorStats, ResolvedCodeAnchor};
pub use memory_engine::{
    ConflictHit, HermitCrabMemoryEngine, IngestReport, InvalidateReport, InvalidateRequest,
    MemoryRecordInput, RecallHit, RecallRequest, RecallResponse, TeacherCommitReport,
    TeacherQuestion, TrajectoryInput,
};
pub use sync::{
    WorkspaceEnginePool, build_teacher_prompt_messages, db_path_for_workspace, norm_ws_key,
    parse_teacher_lesson_response, sync_workspace_sources,
};
