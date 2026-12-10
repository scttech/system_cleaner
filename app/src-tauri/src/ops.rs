//! Long-running operations: run on a worker thread, stream `progress` events, end with a
//! `finished` event. The UI cancels with `cancel(op_id)`.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tidy_core::crash::panic_message;
use tidy_core::scan::{CancelToken, Progress, ProgressSink};

use crate::state::Shared;

#[derive(Clone, Serialize)]
struct ProgressEvent {
    op_id: String,
    phase: String,
    files_seen: u64,
    bytes: u64,
    current_path: String,
}

#[derive(Clone, Serialize)]
struct FinishedEvent {
    op_id: String,
    ok: bool,
    cancelled: bool,
    error: Option<String>,
}

/// Forwards progress to the UI, at most about 20 times a second.
struct EventSink {
    app: AppHandle,
    op_id: String,
    last: Mutex<Instant>,
}

impl ProgressSink for EventSink {
    fn on_progress(&self, p: &Progress<'_>) {
        let mut last = self.last.lock().unwrap();
        if last.elapsed() < Duration::from_millis(50) {
            return;
        }
        *last = Instant::now();
        let _ = self.app.emit(
            "progress",
            ProgressEvent {
                op_id: self.op_id.clone(),
                phase: p.target_id.to_string(),
                files_seen: p.files_seen,
                bytes: p.bytes_found,
                current_path: p.current_path.display().to_string(),
            },
        );
    }
}

/// Starts `job` on its own thread and returns its operation id.
pub fn spawn<F>(app: &AppHandle, shared: &Shared, job: F) -> String
where
    F: FnOnce(&dyn ProgressSink, &CancelToken) -> Result<(), String> + Send + 'static,
{
    let (op_id, cancel) = shared.register();
    let (app, shared, id) = (app.clone(), shared.clone(), op_id.clone());
    std::thread::spawn(move || {
        let sink = EventSink {
            app: app.clone(),
            op_id: id.clone(),
            last: Mutex::new(Instant::now() - Duration::from_secs(1)),
        };
        // A panic must still end the operation, or the UI would wait for it forever. The
        // panic hook has already written the crash report.
        let result =
            catch_unwind(AssertUnwindSafe(|| job(&sink, &cancel))).unwrap_or_else(|p| {
                Err(format!(
                    "Something went wrong and the operation stopped: {}. Check History and the audit log before trying again.",
                    panic_message(p.as_ref())
                ))
            });
        shared.finish(&id);
        let _ = app.emit(
            "finished",
            FinishedEvent {
                op_id: id,
                ok: result.is_ok(),
                cancelled: cancel.is_cancelled(),
                error: result.err(),
            },
        );
    });
    op_id
}
