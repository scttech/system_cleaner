//! Where the disk space goes: sizes of every folder under a root. Strictly read-only.
//!
//! Links are never followed and other filesystems mounted below the root are not entered.
//! Sizes are file sizes, so compressed, sparse or hard-linked files can add up to more than
//! they really occupy.
//!
//! To keep memory bounded, each folder remembers all its subfolders but only its largest
//! files; the rest are lumped together. Every one of the [`FILES_PER_FOLDER`] largest files
//! overall is therefore still listed individually.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rayon::prelude::*;
use serde::Serialize;

use crate::platform;
use crate::scan::{CancelToken, Progress, ProgressSink};

mod explain;
pub use explain::{Command, Drive, Explanation, Finding, Link, Part};

pub const FILES_PER_FOLDER: usize = 50;

#[derive(Debug, thiserror::Error)]
pub enum UsageError {
    #[error("the search was cancelled")]
    Cancelled,
    #[error("not a folder that can be read: {}", .0.display())]
    NotAFolder(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Folder,
    File,
    /// The files in a folder that are too small to list one by one.
    SmallFiles,
}

#[derive(Debug)]
struct Node {
    name: OsString,
    kind: Kind,
    bytes: u64,
    files: u64,
    parent: Option<usize>,
    /// Largest first.
    children: Vec<usize>,
}

/// The measured tree. Node 0 is the root; other nodes are referred to by id.
#[derive(Debug)]
pub struct Usage {
    root: PathBuf,
    nodes: Vec<Node>,
    /// Folders that could not be read, links, and other filesystems.
    skipped: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub id: usize,
    pub name: String,
    pub kind: Kind,
    pub bytes: u64,
    pub files: u64,
}

/// One folder and what is directly inside it.
#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub id: usize,
    pub path: String,
    pub bytes: u64,
    pub files: u64,
    /// From the root down to this folder, inclusive.
    pub crumbs: Vec<Entry>,
    /// Largest first.
    pub entries: Vec<Entry>,
    pub skipped: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct LargeFile {
    pub id: usize,
    pub path: String,
    pub bytes: u64,
    /// The folder that holds it.
    pub folder_id: usize,
}

/// Measures everything under `root`.
pub fn analyze(
    root: &Path,
    sink: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<Usage, UsageError> {
    let not_a_folder = || UsageError::NotAFolder(root.to_path_buf());
    let root = std::path::absolute(root).map_err(|_| not_a_folder())?;
    if fs::read_dir(&root).is_err() {
        return Err(not_a_folder());
    }
    let walker = Walker {
        sink,
        cancel,
        files: AtomicU64::new(0),
        bytes: AtomicU64::new(0),
        skipped: AtomicU64::new(0),
    };
    let tree = walker.folder(&root, root.as_os_str().to_os_string());
    if cancel.is_cancelled() {
        return Err(UsageError::Cancelled);
    }
    let mut nodes = Vec::new();
    flatten(tree, None, &mut nodes);
    Ok(Usage {
        root,
        nodes,
        skipped: walker.skipped.into_inner(),
    })
}

struct Folder {
    name: OsString,
    bytes: u64,
    files: u64,
    folders: Vec<Folder>,
    /// The largest files, largest first.
    large: Vec<(OsString, u64)>,
}

struct Walker<'a> {
    sink: &'a dyn ProgressSink,
    cancel: &'a CancelToken,
    files: AtomicU64,
    bytes: AtomicU64,
    skipped: AtomicU64,
}

impl Walker<'_> {
    fn skip(&self) {
        self.skipped.fetch_add(1, Ordering::Relaxed);
    }

    fn folder(&self, path: &Path, name: OsString) -> Folder {
        let mut out = Folder {
            name,
            bytes: 0,
            files: 0,
            folders: Vec::new(),
            large: Vec::new(),
        };
        if self.cancel.is_cancelled() {
            return out;
        }
        let Ok(read) = fs::read_dir(path) else {
            self.skip();
            return out;
        };
        let mut subfolders = Vec::new();
        for entry in read {
            let Some((entry, md)) = entry.ok().and_then(|e| e.metadata().ok().map(|m| (e, m)))
            else {
                self.skip();
                continue;
            };
            if platform::is_link(&md) {
                self.skip();
            } else if md.is_dir() {
                let child = entry.path();
                if platform::crosses_mount(&child) {
                    self.skip();
                } else {
                    subfolders.push((child, entry.file_name()));
                }
            } else if md.is_file() {
                out.bytes += md.len();
                out.files += 1;
                out.large.push((entry.file_name(), md.len()));
            }
        }

        let files = self.files.fetch_add(out.files, Ordering::Relaxed) + out.files;
        let bytes = self.bytes.fetch_add(out.bytes, Ordering::Relaxed) + out.bytes;
        self.sink.on_progress(&Progress {
            target_id: "usage",
            files_seen: files,
            bytes_found: bytes,
            current_path: path,
        });

        out.large
            .sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        out.large.truncate(FILES_PER_FOLDER);
        out.large.shrink_to_fit();

        out.folders = subfolders
            .into_par_iter()
            .map(|(p, n)| self.folder(&p, n))
            .collect();
        for f in &out.folders {
            out.bytes += f.bytes;
            out.files += f.files;
        }
        out
    }
}

/// Adds `folder` and everything in it to `nodes`, returning its id.
fn flatten(folder: Folder, parent: Option<usize>, nodes: &mut Vec<Node>) -> usize {
    let id = nodes.len();
    nodes.push(Node {
        name: folder.name,
        kind: Kind::Folder,
        bytes: folder.bytes,
        files: folder.files,
        parent,
        children: Vec::new(),
    });

    let own_files = folder.files - folder.folders.iter().map(|f| f.files).sum::<u64>();
    let own_bytes = folder.bytes - folder.folders.iter().map(|f| f.bytes).sum::<u64>();
    let listed_files = folder.large.len() as u64;
    let listed_bytes: u64 = folder.large.iter().map(|f| f.1).sum();

    let mut children: Vec<usize> = folder
        .folders
        .into_iter()
        .map(|f| flatten(f, Some(id), nodes))
        .collect();
    let mut leaf = |name: OsString, kind, bytes, files, nodes: &mut Vec<Node>| {
        children.push(nodes.len());
        nodes.push(Node {
            name,
            kind,
            bytes,
            files,
            parent: Some(id),
            children: Vec::new(),
        });
    };
    for (name, bytes) in folder.large {
        leaf(name, Kind::File, bytes, 1, nodes);
    }
    let rest = own_files - listed_files;
    if rest > 0 {
        let name = format!("{rest} smaller files").into();
        leaf(
            name,
            Kind::SmallFiles,
            own_bytes - listed_bytes,
            rest,
            nodes,
        );
    }

    children.sort_by(|&a, &b| {
        let (a, b) = (&nodes[a], &nodes[b]);
        b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name))
    });
    nodes[id].children = children;
    id
}

impl Usage {
    pub fn total_bytes(&self) -> u64 {
        self.nodes[0].bytes
    }

    fn entry(&self, id: usize) -> Entry {
        let n = &self.nodes[id];
        Entry {
            id,
            name: n.name.to_string_lossy().into_owned(),
            kind: n.kind,
            bytes: n.bytes,
            files: n.files,
        }
    }

    /// The path of a node, for display.
    fn path_of(&self, id: usize) -> PathBuf {
        match self.nodes[id].parent {
            None => self.root.clone(),
            Some(p) => self.path_of(p).join(&self.nodes[id].name),
        }
    }

    /// The exact path of a file or folder. `None` for an unknown id, and for the lumped
    /// "smaller files", which are not one thing on disk.
    pub fn path(&self, id: usize) -> Option<PathBuf> {
        self.nodes.get(id).filter(|n| n.kind != Kind::SmallFiles)?;
        Some(self.path_of(id))
    }

    /// The folder with this id. `None` if there is no such folder.
    pub fn view(&self, id: usize) -> Option<View> {
        let node = self.nodes.get(id).filter(|n| n.kind == Kind::Folder)?;
        let mut crumbs: Vec<Entry> = std::iter::successors(Some(id), |&i| self.nodes[i].parent)
            .map(|i| self.entry(i))
            .collect();
        crumbs.reverse();
        Some(View {
            id,
            path: self.path_of(id).display().to_string(),
            bytes: node.bytes,
            files: node.files,
            crumbs,
            entries: node.children.iter().map(|&c| self.entry(c)).collect(),
            skipped: self.skipped,
        })
    }

    /// The largest files anywhere under the root, at most [`FILES_PER_FOLDER`] of them
    /// being guaranteed complete.
    pub fn largest_files(&self, limit: usize) -> Vec<LargeFile> {
        let mut ids: Vec<usize> = (0..self.nodes.len())
            .filter(|&i| self.nodes[i].kind == Kind::File)
            .collect();
        ids.sort_by_key(|&i| std::cmp::Reverse(self.nodes[i].bytes));
        ids.into_iter()
            .take(limit)
            .map(|i| LargeFile {
                id: i,
                path: self.path_of(i).display().to_string(),
                bytes: self.nodes[i].bytes,
                folder_id: self.nodes[i].parent.unwrap_or(0),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::NullSink;
    use crate::testutil::{dir_link, write_file};

    fn run(root: &Path) -> Usage {
        analyze(root, &NullSink, &CancelToken::new()).unwrap()
    }

    fn summary(v: &View) -> Vec<(&str, u64)> {
        v.entries
            .iter()
            .map(|e| (e.name.as_str(), e.bytes))
            .collect()
    }

    #[test]
    fn folder_sizes_add_up_and_the_largest_come_first() {
        let t = tempfile::tempdir().unwrap();
        write_file(&t.path().join("small.bin"), 10);
        write_file(&t.path().join("big/a.bin"), 300);
        write_file(&t.path().join("big/deeper/b.bin"), 500);
        write_file(&t.path().join("mid/c.bin"), 100);

        let u = run(t.path());
        assert_eq!(u.total_bytes(), 910);
        let top = u.view(0).unwrap();
        assert_eq!(top.files, 4);
        assert_eq!(
            summary(&top),
            [("big", 800), ("mid", 100), ("small.bin", 10)]
        );

        let big = u.view(top.entries[0].id).unwrap();
        assert_eq!(summary(&big), [("deeper", 500), ("a.bin", 300)]);
        assert_eq!(big.crumbs.len(), 2);
        assert_eq!(big.crumbs[1].name, "big");
        assert!(big.path.ends_with("big"));
    }

    #[test]
    fn the_largest_files_are_found_wherever_they_are() {
        let t = tempfile::tempdir().unwrap();
        write_file(&t.path().join("a/b/c/huge.bin"), 900);
        write_file(&t.path().join("top.bin"), 50);
        let u = run(t.path());
        let largest = u.largest_files(1);
        assert_eq!(largest[0].bytes, 900);
        assert!(largest[0].path.ends_with("huge.bin"));
        let exact = u.path(largest[0].id).unwrap();
        assert_eq!(exact, t.path().join("a/b/c/huge.bin"));
        assert!(u.path(999).is_none());
        assert!(u.view(largest[0].folder_id).unwrap().path.ends_with("c"));
    }

    #[test]
    fn many_small_files_are_lumped_together_without_losing_bytes() {
        let t = tempfile::tempdir().unwrap();
        for i in 0..FILES_PER_FOLDER + 7 {
            write_file(&t.path().join(format!("{i:03}")), 2);
        }
        let v = run(t.path()).view(0).unwrap();
        assert_eq!(v.entries.len(), FILES_PER_FOLDER + 1);
        let rest = v
            .entries
            .iter()
            .find(|e| e.kind == Kind::SmallFiles)
            .unwrap();
        assert_eq!((rest.files, rest.bytes), (7, 14));
        assert_eq!(v.bytes, v.entries.iter().map(|e| e.bytes).sum::<u64>());
    }

    #[test]
    fn lumped_files_have_no_path() {
        let t = tempfile::tempdir().unwrap();
        for i in 0..=FILES_PER_FOLDER {
            write_file(&t.path().join(format!("{i:03}")), 2);
        }
        let u = run(t.path());
        let entries = u.view(0).unwrap().entries;
        let rest = entries.iter().find(|e| e.kind == Kind::SmallFiles).unwrap();
        assert!(u.path(rest.id).is_none());
    }

    #[test]
    fn links_are_not_followed() {
        let t = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        write_file(&outside.path().join("x.bin"), 1000);
        write_file(&t.path().join("y.bin"), 1);
        if !dir_link(&t.path().join("link"), outside.path()) {
            return;
        }
        let u = run(t.path());
        assert_eq!(u.total_bytes(), 1);
        assert_eq!(u.view(0).unwrap().skipped, 1);
    }

    #[test]
    fn only_folders_can_be_opened_or_analyzed() {
        let t = tempfile::tempdir().unwrap();
        write_file(&t.path().join("f"), 1);
        let u = run(t.path());
        let file = u.view(0).unwrap().entries[0].id;
        assert!(u.view(file).is_none());
        assert!(u.view(999).is_none());
        assert!(matches!(
            analyze(&t.path().join("f"), &NullSink, &CancelToken::new()),
            Err(UsageError::NotAFolder(_))
        ));
    }

    #[test]
    fn cancelling_stops() {
        let t = tempfile::tempdir().unwrap();
        let cancel = CancelToken::new();
        cancel.cancel();
        assert!(matches!(
            analyze(t.path(), &NullSink, &cancel),
            Err(UsageError::Cancelled)
        ));
    }
}
