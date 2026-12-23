//! Sizes, counts and dates as people read them.

/// 1 KB is 1,024 bytes, like in Windows Explorer.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["bytes", "KB", "MB", "GB", "TB", "PB"];
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 999.5 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    match (unit, value) {
        (0, _) if bytes == 1 => "1 byte".into(),
        (0, _) => format!("{bytes} bytes"),
        (_, v) if v < 9.995 => format!("{v:.2} {}", UNITS[unit]),
        (_, v) if v < 99.95 => format!("{v:.1} {}", UNITS[unit]),
        (_, v) => format!("{v:.0} {}", UNITS[unit]),
    }
}

/// 1234567 becomes "1,234,567".
pub fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "1 file", "12 files".
pub fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", count(n), if n == 1 { one } else { many })
}

/// Cuts a path in the middle until it fits, so that the end of the name stays readable.
pub fn middle(path: &str, fits: impl Fn(&str) -> bool) -> String {
    if fits(path) {
        return path.into();
    }
    let all: Vec<char> = path.chars().collect();
    let name = all.iter().rev().take_while(|&&c| c != '\\' && c != '/').count() + 1;
    let cut = |keep: usize| {
        let end = name.clamp(keep * 6 / 10, (keep * 8 / 10).max(keep * 6 / 10));
        let (start, end) = (&all[..keep - end], &all[all.len() - end..]);
        start.iter().chain(&['…']).chain(end).collect::<String>()
    };
    let (mut low, mut high) = (0, all.len() - 1);
    while low < high {
        let half = (low + high).div_ceil(2);
        if fits(&cut(half)) { low = half } else { high = half - 1 }
    }
    cut(low)
}

/// Days since 1970-01-01 as "14 Mar 2024".
pub fn date(days: i64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    // Howard Hinnant's days-to-civil algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{day} {} {year}", MONTHS[(month - 1) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_paths_lose_their_middle() {
        let fits = |n: usize| move |s: &str| s.chars().count() <= n;
        let path = r"C:\Users\Sam\Pictures\2023\Summer in the mountains\IMG_2041.jpg";
        assert_eq!(middle(path, fits(200)), path);
        let short = middle(path, fits(30));
        assert!(short.ends_with(r"\IMG_2041.jpg") && short.starts_with(r"C:\Users") && short.chars().count() == 30, "{short}");
        let short = middle(&format!(r"C:\a\{}.mp4", "x".repeat(300)), fits(30));
        assert!(short.starts_with(r"C:\a\") && short.ends_with("xx.mp4") && short.chars().count() == 30, "{short}");
        assert_eq!(middle("éé", fits(1)), "…");
    }

    #[test]
    fn sizes() {
        assert_eq!(size(0), "0 bytes");
        assert_eq!(size(1), "1 byte");
        assert_eq!(size(999), "999 bytes");
        assert_eq!(size(1000), "0.98 KB");
        assert_eq!(size(1536), "1.50 KB");
        assert_eq!(size(5 * 1024 * 1024 * 1024), "5.00 GB");
        assert_eq!(size(1023 * 1024 * 1024), "1.00 GB");
        assert_eq!(size(u64::MAX), "16384 PB");
    }

    #[test]
    fn counts_and_dates() {
        assert_eq!(count(0), "0");
        assert_eq!(count(999), "999");
        assert_eq!(count(1_234_567), "1,234,567");
        assert_eq!(plural(1, "file", "files"), "1 file");
        assert_eq!(date(0), "1 Jan 1970");
        assert_eq!(date(11_016), "29 Feb 2000");
        assert_eq!(date(20_810), "23 Dec 2026");
        assert_eq!(date(-1), "31 Dec 1969");
    }
}
