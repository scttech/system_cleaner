//! A look inside a file, to help someone decide which duplicates they care about.
//! Read-only. The contents are returned to the caller and never logged or stored.
//!
//! The kind of file is judged by its contents, not its name.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::Serialize;

use crate::platform;

/// Larger images are not loaded.
const MAX_IMAGE: u64 = 15 * 1024 * 1024;
/// How much of a text file is shown.
const MAX_TEXT: usize = 4 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Preview {
    Image {
        mime: &'static str,
        base64: String,
    },
    Text {
        text: String,
        /// True if the file goes on beyond what is shown.
        truncated: bool,
    },
    Unavailable {
        reason: String,
    },
}

fn unavailable(reason: impl Into<String>) -> Preview {
    Preview::Unavailable {
        reason: reason.into(),
    }
}

pub fn preview(path: &Path) -> Preview {
    read(path).unwrap_or_else(|e| unavailable(format!("The file could not be read: {e}")))
}

fn read(path: &Path) -> io::Result<Preview> {
    let md = fs::symlink_metadata(path)?;
    if !md.is_file() || platform::is_link(&md) {
        return Ok(unavailable("This is not an ordinary file."));
    }
    let mut file = File::open(path)?;
    let mut head = Vec::new();
    // One byte more than is shown, to know whether there is more.
    (&mut file)
        .take(MAX_TEXT as u64 + 1)
        .read_to_end(&mut head)?;

    if let Some(mime) = image_type(&head) {
        if md.len() > MAX_IMAGE {
            return Ok(unavailable("This image is too large to preview."));
        }
        let mut all = head;
        file.take(MAX_IMAGE).read_to_end(&mut all)?;
        return Ok(Preview::Image {
            mime,
            base64: STANDARD.encode(all),
        });
    }

    let truncated = head.len() > MAX_TEXT;
    head.truncate(MAX_TEXT);
    Ok(match as_text(&head, truncated) {
        Some(text) => Preview::Text { text, truncated },
        None => unavailable("There is no preview for this kind of file."),
    })
}

/// The image types a web view can show, recognised by their first bytes.
fn image_type(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if head.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else if head.starts_with(b"BM") && head.get(6..10) == Some(&[0, 0, 0, 0]) {
        Some("image/bmp")
    } else {
        None
    }
}

/// `bytes` as text, if it looks like text: valid UTF-8 without control characters other
/// than whitespace. If `cut` the last character may be incomplete.
fn as_text(bytes: &[u8], cut: bool) -> Option<String> {
    let text = match std::str::from_utf8(bytes) {
        Ok(t) => t,
        Err(e) if cut && e.error_len().is_none() => {
            std::str::from_utf8(&bytes[..e.valid_up_to()]).ok()?
        }
        Err(_) => return None,
    };
    let binary = text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\x0c'));
    (!text.is_empty() && !binary).then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(contents: &[u8]) -> Preview {
        let dir = tempfile::tempdir().unwrap();
        // The name is misleading on purpose: only the contents count.
        let p = dir.path().join("file.dat");
        fs::write(&p, contents).unwrap();
        preview(&p)
    }

    #[test]
    fn images_are_recognised_by_content() {
        let png = b"\x89PNG\r\n\x1a\nrest";
        assert_eq!(
            of(png),
            Preview::Image {
                mime: "image/png",
                base64: STANDARD.encode(png),
            }
        );
        assert!(matches!(
            of(b"\xff\xd8\xff\xe0data"),
            Preview::Image {
                mime: "image/jpeg",
                ..
            }
        ));
    }

    #[test]
    fn a_whole_large_image_is_returned() {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.resize(MAX_TEXT * 3, 7);
        let Preview::Image { base64, .. } = of(&png) else {
            panic!("expected an image");
        };
        assert_eq!(STANDARD.decode(base64).unwrap(), png);
    }

    #[test]
    fn short_text_is_shown_whole() {
        assert_eq!(
            of(b"hello\r\n\tworld\n"),
            Preview::Text {
                text: "hello\r\n\tworld\n".into(),
                truncated: false,
            }
        );
    }

    #[test]
    fn long_text_is_cut_without_splitting_a_character() {
        // An odd length of 2-byte characters puts the cut in the middle of one.
        let long = format!("a{}", "é".repeat(MAX_TEXT));
        let Preview::Text { text, truncated } = of(long.as_bytes()) else {
            panic!("expected text");
        };
        assert!(truncated);
        assert!(text.len() < MAX_TEXT && long.starts_with(&text));
    }

    #[test]
    fn binary_empty_and_missing_files_have_no_preview() {
        for contents in [&b"\x00\x01\x02"[..], &b"\xfe\xfe\xfe"[..], &b""[..]] {
            assert!(matches!(of(contents), Preview::Unavailable { .. }));
        }
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            preview(&dir.path().join("gone")),
            Preview::Unavailable { .. }
        ));
        assert!(matches!(preview(dir.path()), Preview::Unavailable { .. }));
    }
}
