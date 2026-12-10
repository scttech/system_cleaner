use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use std::path::PathBuf;

use tidy_core::datadir;
use tidy_core::dupes::DupeResult;
use tidy_core::insights::shortcuts::ShortcutReport;
use tidy_core::journal::Journal;
use tidy_core::oldfiles::OldResult;
use tidy_core::plan::{CleanReport, ScanResult};
use tidy_core::scan::CancelToken;
use tidy_core::settings::SettingsStore;
use tidy_core::usage::Usage;

/// `run` has already checked that the application data folder can be located.
fn data_dir() -> PathBuf {
    datadir::current().expect("could not locate the application data folder")
}

/// Everything the commands share. Cheap to clone (it is an `Arc`).
#[derive(Clone)]
pub struct Shared(Arc<Inner>);

pub struct Inner {
    pub scan: Mutex<Option<ScanResult>>,
    pub dupes: Mutex<Option<(DupeResult, Vec<PathBuf>)>>,
    pub report: Mutex<Option<CleanReport>>,
    pub usage: Mutex<Option<Usage>>,
    pub shortcuts: Mutex<Option<ShortcutReport>>,
    pub old: Mutex<Option<OldResult>>,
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
            scan: Mutex::new(None),
            dupes: Mutex::new(None),
            report: Mutex::new(None),
            usage: Mutex::new(None),
            shortcuts: Mutex::new(None),
            old: Mutex::new(None),
            ops: Mutex::new(HashMap::new()),
            next_op: AtomicU64::new(1),
        })))
    }

    /// Opened on each use, so that moving the data folder takes effect at once.
    pub fn settings(&self) -> SettingsStore {
        SettingsStore::open(data_dir().join("settings.json"))
    }

    pub fn journal(&self) -> Journal {
        Journal::open(data_dir().join("changes"))
    }

    /// True while a scan, clean or search is running.
    pub fn busy(&self) -> bool {
        !self.ops.lock().unwrap().is_empty()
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
