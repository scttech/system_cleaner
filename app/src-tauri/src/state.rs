use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use std::path::PathBuf;

use tidy_core::dupes::DupeResult;
use tidy_core::journal::Journal;
use tidy_core::plan::{CleanReport, ScanResult};
use tidy_core::scan::CancelToken;
use tidy_core::settings::SettingsStore;

/// Everything the commands share. Cheap to clone (it is an `Arc`).
#[derive(Clone)]
pub struct Shared(Arc<Inner>);

pub struct Inner {
    pub settings: SettingsStore,
    pub journal: Journal,
    pub scan: Mutex<Option<ScanResult>>,
    pub dupes: Mutex<Option<(DupeResult, Vec<PathBuf>)>>,
    pub report: Mutex<Option<CleanReport>>,
    ops: Mutex<HashMap<String, CancelToken>>,
    next_op: AtomicU64,
}

impl std::ops::Deref for Shared {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl Shared {
    pub fn new() -> Result<Self, String> {
        Ok(Self(Arc::new(Inner {
            settings: SettingsStore::open_default().map_err(|e| e.to_string())?,
            journal: Journal::open_default().map_err(|e| e.to_string())?,
            scan: Mutex::new(None),
            dupes: Mutex::new(None),
            report: Mutex::new(None),
            ops: Mutex::new(HashMap::new()),
            next_op: AtomicU64::new(1),
        })))
    }

    pub fn register(&self) -> (String, CancelToken) {
        let id = format!("op-{}", self.next_op.fetch_add(1, Ordering::Relaxed));
        let token = CancelToken::new();
        self.ops.lock().unwrap().insert(id.clone(), token.clone());
        (id, token)
    }

    pub fn finish(&self, id: &str) {
        self.ops.lock().unwrap().remove(id);
    }

    pub fn cancel(&self, id: &str) {
        if let Some(t) = self.ops.lock().unwrap().get(id) {
            t.cancel();
        }
    }
}
