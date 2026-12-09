//! File hashing for the duplicate pipeline. BLAKE3, streamed, so memory use stays flat
//! however large the file is.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// How much of each end of a file the cheap first-pass hash covers.
pub(super) const PARTIAL_BYTES: u64 = 4096;

const BUF: usize = 1 << 20;

/// Hashes the first and last `PARTIAL_BYTES` of the file. Files no longer than twice that
/// are hashed whole, so for them this *is* the full hash.
pub(super) fn partial_hash(path: &Path, size: u64) -> io::Result<blake3::Hash> {
    let mut f = File::open(path)?;
    let mut h = blake3::Hasher::new();
    if size <= 2 * PARTIAL_BYTES {
        io::copy(&mut f, &mut h)?;
    } else {
        let mut buf = vec![0u8; PARTIAL_BYTES as usize];
        f.read_exact(&mut buf)?;
        h.update(&buf);
        f.seek(SeekFrom::End(-(PARTIAL_BYTES as i64)))?;
        f.read_exact(&mut buf)?;
        h.update(&buf);
    }
    Ok(h.finalize())
}

/// Hashes the whole file.
pub(super) fn full_hash(path: &Path) -> io::Result<blake3::Hash> {
    let mut f = File::open(path)?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; BUF];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize())
}

/// The full-content hash as lowercase hex, as stored in results and plans.
pub fn hash_file(path: &Path) -> io::Result<String> {
    full_hash(path).map(|h| h.to_hex().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::write_file;

    fn bytes(dir: &Path, name: &str, data: &[u8]) -> std::path::PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, data).unwrap();
        p
    }

    #[test]
    fn identical_content_hashes_identically_and_different_content_differs() {
        let d = tempfile::tempdir().unwrap();
        let a = bytes(d.path(), "a", b"hello world");
        let b = bytes(d.path(), "b", b"hello world");
        let c = bytes(d.path(), "c", b"hello worle");
        assert_eq!(full_hash(&a).unwrap(), full_hash(&b).unwrap());
        assert_ne!(full_hash(&a).unwrap(), full_hash(&c).unwrap());
        assert_eq!(
            hash_file(&a).unwrap(),
            blake3::hash(b"hello world").to_hex().to_string()
        );
    }

    #[test]
    fn small_files_partial_equals_full() {
        let d = tempfile::tempdir().unwrap();
        let data = vec![7u8; (2 * PARTIAL_BYTES) as usize];
        let p = bytes(d.path(), "p", &data);
        assert_eq!(
            partial_hash(&p, data.len() as u64).unwrap(),
            full_hash(&p).unwrap()
        );
    }

    #[test]
    fn partial_hash_covers_both_ends_but_not_the_middle() {
        let d = tempfile::tempdir().unwrap();
        let n = (PARTIAL_BYTES * 4) as usize;
        let base = vec![1u8; n];
        let mut head = base.clone();
        head[0] = 9;
        let mut tail = base.clone();
        tail[n - 1] = 9;
        let mut middle = base.clone();
        middle[n / 2] = 9;
        let size = n as u64;
        let p = |name, data: &[u8]| bytes(d.path(), name, data);
        let (a, h, t, m) = (p("a", &base), p("h", &head), p("t", &tail), p("m", &middle));
        let pa = partial_hash(&a, size).unwrap();
        assert_ne!(pa, partial_hash(&h, size).unwrap(), "first bytes matter");
        assert_ne!(pa, partial_hash(&t, size).unwrap(), "last bytes matter");
        // The middle is invisible to the cheap hash, which is exactly why a full hash follows.
        assert_eq!(pa, partial_hash(&m, size).unwrap());
        assert_ne!(full_hash(&a).unwrap(), full_hash(&m).unwrap());
    }

    #[test]
    fn full_hash_is_independent_of_buffer_boundaries() {
        let d = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..(BUF * 2 + 123)).map(|i| (i % 251) as u8).collect();
        let p = bytes(d.path(), "big", &data);
        assert_eq!(full_hash(&p).unwrap(), blake3::hash(&data));
    }

    #[test]
    fn missing_files_are_errors_not_panics() {
        let d = tempfile::tempdir().unwrap();
        assert!(full_hash(&d.path().join("nope")).is_err());
        assert!(partial_hash(&d.path().join("nope"), 1).is_err());
        write_file(&d.path().join("x"), 1);
    }
}
