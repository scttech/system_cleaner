//! The real registry, under `HKEY_CURRENT_USER`, through `winreg`.

use std::io;

use winreg::enums::*;
use winreg::{RegKey, RegValue};

use super::{AuthorizedKey, KeyDump, RegistryStore, ValueDump};

pub struct WinStore;

fn rtype(n: u32) -> io::Result<RegType> {
    Ok(match n {
        0 => REG_NONE,
        1 => REG_SZ,
        2 => REG_EXPAND_SZ,
        3 => REG_BINARY,
        4 => REG_DWORD,
        5 => REG_DWORD_BIG_ENDIAN,
        6 => REG_LINK,
        7 => REG_MULTI_SZ,
        8 => REG_RESOURCE_LIST,
        9 => REG_FULL_RESOURCE_DESCRIPTOR,
        10 => REG_RESOURCE_REQUIREMENTS_LIST,
        11 => REG_QWORD,
        _ => return Err(io::Error::other(format!("unknown registry value type {n}"))),
    })
}

fn dump_key(key: &RegKey, name: &str) -> io::Result<KeyDump> {
    let mut values = Vec::new();
    for item in key.enum_values() {
        let (vname, v) = item?;
        values.push(ValueDump::new(&vname, v.vtype as u32, &v.bytes));
    }
    let mut subkeys = Vec::new();
    for sub in key.enum_keys() {
        let sub = sub?;
        let child = key.open_subkey_with_flags(&sub, KEY_READ)?;
        subkeys.push(dump_key(&child, &sub)?);
    }
    Ok(KeyDump {
        name: name.into(),
        values,
        subkeys,
    })
}

fn fill(key: &RegKey, dump: &KeyDump) -> io::Result<()> {
    for v in &dump.values {
        let bytes = super::hex_decode(&v.data)
            .ok_or_else(|| io::Error::other("backup holds invalid value data"))?;
        key.set_raw_value(
            &v.name,
            &RegValue {
                bytes: bytes.into(),
                vtype: rtype(v.vtype)?,
            },
        )?;
    }
    for sub in &dump.subkeys {
        let (child, _) = key.create_subkey_with_flags(&sub.name, KEY_READ | KEY_WRITE)?;
        fill(&child, sub)?;
    }
    Ok(())
}

fn last(path: &str) -> (&str, &str) {
    path.rsplit_once('\\').unwrap_or(("", path))
}

impl RegistryStore for WinStore {
    fn read_tree(&self, key: &AuthorizedKey) -> io::Result<Option<KeyDump>> {
        let (_, name) = last(key.path());
        match RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(key.path(), KEY_READ) {
            Ok(k) => dump_key(&k, name).map(Some),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn delete_tree(&self, key: &AuthorizedKey) -> io::Result<()> {
        let (parent, name) = last(key.path());
        let p = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(parent, KEY_READ | KEY_WRITE)?;
        p.delete_subkey_all(name)
    }

    fn create_tree(&self, key: &AuthorizedKey, dump: &KeyDump) -> io::Result<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if hkcu.open_subkey_with_flags(key.path(), KEY_READ).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "key already exists",
            ));
        }
        let (k, _) = hkcu.create_subkey_with_flags(key.path(), KEY_READ | KEY_WRITE)?;
        fill(&k, dump)
    }
}
