//! Change stamps: `milliseconds-counter-replica`, compared as text.

pub const ZERO_STAMP: &str = "0000000000000-0000-00000000";

/// Stamps from other devices stop at the year 2100. Past the 13 digits there is no next stamp,
/// and nothing else could be saved. The paused Android app does not have this limit yet.
pub const LAST_IMPORTED: &str = "4102444800000-0000-00000000";

const LAST_COUNTER: u32 = 9999;

/// Next stamp: always larger than `last`, even with the clock behind.
///
/// `None` if `last` is not a stamp or there is no room for another one.
pub fn stamp(now_ms: u64, last: &str, replica: &str) -> Option<String> {
    if !is_stamp(last) {
        return None;
    }
    let last_ms: u64 = last.get(..13)?.parse().ok()?;
    let last_counter: u32 = last.get(14..18)?.parse().ok()?;
    let (ms, counter) = if now_ms > last_ms {
        (now_ms, 0)
    } else if last_counter < LAST_COUNTER {
        (last_ms, last_counter + 1)
    } else {
        (last_ms + 1, 0)
    };
    Some(format!("{ms:013}-{counter:04}-{replica}")).filter(|next| is_stamp(next))
}

/// 13 digits, 4 digits and 8 lowercase hex digits, joined by `-`.
pub fn is_stamp(text: &str) -> bool {
    text.len() == ZERO_STAMP.len()
        && text.bytes().enumerate().all(|(i, b)| match i {
            13 | 18 => b == b'-',
            0..18 => b.is_ascii_digit(),
            _ => matches!(b, b'0'..=b'9' | b'a'..=b'f'),
        })
}
