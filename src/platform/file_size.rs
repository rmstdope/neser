//! A file's size as a player reads it: bytes under 1 KB, whole KB under 1 MB, then whole MB.

/// The size rounded down, for a file that is too small.
pub fn rounded_down(len: usize) -> String {
    written(len, |len, unit| len / unit)
}

/// The size rounded up, for a file that is too big.
pub fn rounded_up(len: usize) -> String {
    written(len, usize::div_ceil)
}

fn written(len: usize, divide: fn(usize, usize) -> usize) -> String {
    const KB: usize = 1024;
    const MB: usize = 1024 * KB;
    match len {
        1 => "1 byte".to_string(),
        _ if len < KB => format!("{len} bytes"),
        _ if len < MB => format!("{} KB", divide(len, KB)),
        _ => format!("{} MB", divide(len, MB)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KB: usize = 1024;
    const MB: usize = 1024 * 1024;

    #[test]
    fn under_one_kb_is_written_in_bytes() {
        assert_eq!(rounded_down(0), "0 bytes");
        assert_eq!(rounded_down(1), "1 byte");
        assert_eq!(rounded_down(120), "120 bytes");
        assert_eq!(rounded_up(KB - 1), "1023 bytes");
    }

    #[test]
    fn a_small_file_rounds_down() {
        assert_eq!(rounded_down(KB), "1 KB");
        assert_eq!(rounded_down(32 * KB - 1), "31 KB");
        assert_eq!(rounded_down(MB - 1), "1023 KB");
        assert_eq!(rounded_down(2 * MB - 1), "1 MB");
    }

    #[test]
    fn a_big_file_rounds_up() {
        assert_eq!(rounded_up(KB + 1), "2 KB");
        assert_eq!(rounded_up(32 * MB + 1), "33 MB");
        assert_eq!(rounded_up(40 * MB), "40 MB");
    }
}
