

#[cfg(test)]
mod g3_integration_tests;
#[cfg(test)]
mod persistence_tests;

pub mod extract;
pub mod models_task;
pub mod persistence;
pub mod resume;
pub mod state;
pub mod verify;
pub mod worker;

pub use extract::{cleanup_zip, commit_program_config, detect_top_dir, extract_program_zip};
pub use models_task::{
    commit_model_config, default_groups, installed_groups, plan_model_downloads,
};
pub use resume::{
    decide_resume, discard, part_path, prepare_request, ResumeDecision, DISCARD_MESSAGE,
};
pub use state::{
    safe_join, CancelToken, DownloadTask, FileItem, TaskKind, TaskStatus, VerifyState, WriteGuard,
};
pub use verify::{atomic_commit, check_size, finalize_download, mismatch_error, sha256_stream};
pub use worker::{
    clamp_concurrency, fail_cleanup, max_concurrent, mirror_url, DeleteResult, DownloadManager,
    TaskQueue,
};


pub use crate::events::EventBus;
pub use crate::net::client::parse_content_range;
