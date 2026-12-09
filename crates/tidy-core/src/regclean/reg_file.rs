//! Writes a backup as a standard `.reg` file, so a key can be restored without Tidy by
//! double-clicking it (or `reg import`). Every value is written as `hex(type):...`, which
//! is lossless for every type.

use super::KeyDump;

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn hex_line(vtype: u32, data: &[u8]) -> String {
    let bytes: Vec<String> = data.iter().map(|b| format!("{b:02x}")).collect();
    // Binary has its own short form; everything else carries the type number.
    let head = if vtype == 3 {
        "hex:".to_string()
    } else {
        format!("hex({vtype:x}):")
    };
    head + &bytes.join(",")
}

fn section(path: &str, dump: &KeyDump, out: &mut String) {
    out.push_str(&format!("[HKEY_CURRENT_USER\\{path}]\r\n"));
    for v in &dump.values {
        let name = if v.name.is_empty() {
            "@".to_string()
        } else {
            quote(&v.name)
        };
        let data = super::hex_decode(&v.data).unwrap_or_default();
        out.push_str(&format!("{name}={}\r\n", hex_line(v.vtype, &data)));
    }
    out.push_str("\r\n");
    for sub in &dump.subkeys {
        section(&format!("{path}\\{}", sub.name), sub, out);
    }
}

/// The `.reg` file contents (UTF-16LE with a byte-order mark, as `regedit` writes them).
pub fn to_reg_file(keys: &[(String, KeyDump)]) -> Vec<u8> {
    let mut text = String::from("Windows Registry Editor Version 5.00\r\n\r\n");
    for (path, dump) in keys {
        section(path, dump, &mut text);
    }
    let mut out = vec![0xFF, 0xFE];
    for u in text.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}
