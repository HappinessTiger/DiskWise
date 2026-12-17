use chrono::Utc;

/// Returns `true` if a file's last-modified timestamp falls inside the protected hot-file window
/// (meaning an installer, IDE, or running application may still be actively writing/reading it).
pub fn is_hot_file(modified_unix_secs: i64, hot_window_minutes: u32) -> bool {
    if hot_window_minutes == 0 || modified_unix_secs <= 0 {
        return false;
    }
    let now = Utc::now().timestamp();
    let window_secs = (hot_window_minutes as i64) * 60;
    (now - modified_unix_secs) < window_secs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hot_file_window() {
        let now = Utc::now().timestamp();
        assert!(is_hot_file(now - 60, 15)); // 1 min ago -> hot
        assert!(!is_hot_file(now - 3600, 15)); // 1 hour ago -> safe
        assert!(!is_hot_file(now - 10, 0)); // disabled -> not hot
    }
}
