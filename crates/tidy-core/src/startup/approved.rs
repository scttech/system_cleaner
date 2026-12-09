//! The `StartupApproved` value format Windows uses (and Task Manager reads and writes) to
//! mark a startup entry enabled or disabled without deleting it.
//!
//! 12 bytes: the first byte is `0x02` (or `0x06`) when enabled and `0x03` when disabled;
//! bytes 4..12 hold the time of the change as a FILETIME. A missing value means enabled.

const LEN: usize = 12;
/// 100 ns ticks from 1601-01-01 to 1970-01-01.
const EPOCH_DIFF_TICKS: u64 = 116_444_736_000_000_000;

/// Whether a stored value means "enabled". Anything unreadable counts as enabled, so Tidy
/// never reports an entry as disabled on a guess.
pub fn decode(bytes: &[u8]) -> bool {
    match bytes.first() {
        Some(b) => b & 1 == 0,
        None => true,
    }
}

pub fn encode(enabled: bool, unix_secs: u64) -> [u8; LEN] {
    let mut v = [0u8; LEN];
    if enabled {
        v[0] = 0x02;
    } else {
        v[0] = 0x03;
        let ticks = unix_secs
            .saturating_mul(10_000_000)
            .saturating_add(EPOCH_DIFF_TICKS);
        v[4..].copy_from_slice(&ticks.to_le_bytes());
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_follows_the_low_bit_and_defaults_to_enabled() {
        assert!(decode(&[0x02, 0, 0, 0]));
        assert!(decode(&[0x06, 0, 0, 0]));
        assert!(!decode(&[0x03, 0, 0, 0]));
        assert!(decode(&[]));
    }

    #[test]
    fn encode_round_trips_and_stamps_the_time() {
        let off = encode(false, 1_700_000_000);
        assert_eq!(off.len(), 12);
        assert!(!decode(&off));
        let ticks = u64::from_le_bytes(off[4..].try_into().unwrap());
        assert_eq!(ticks, 1_700_000_000 * 10_000_000 + EPOCH_DIFF_TICKS);
        let on = encode(true, 5);
        assert!(decode(&on));
        assert_eq!(&on[1..], &[0u8; 11]);
    }
}
