// sizes in, sizes out. no disk, no drama

// for ordering signs
use std::cmp::Ordering;

// one kibibyte. 1024, because it is disks we are counting
const KIB: f64 = 1024.0;

// turn '50m' or '1.21 GiB' into bytes for --max-growth
pub fn parse_size(text: &str) -> Option<u64> {
    // stray spaces around the flag value happen
    let text = text.trim();
    // first character that is not part of the number
    let split = text
        .find(|c: char| !c.is_ascii_digit() && c != '.' && c != '+' && c != '-')
        // no unit at all means plain bytes
        .unwrap_or(text.len());
    // number on the left, unit on the right
    let (number, unit) = text.split_at(split);
    // bad number, bad size. no panic
    let value: f64 = number.parse().ok()?;
    // nan, inf and negative do not make sense as a limit
    if !value.is_finite() || value < 0.0 {
        // nope
        return None;
    }
    // short flags from --max-growth and long ones from the examples both work
    let multiplier = match unit.trim().to_ascii_lowercase().as_str() {
        // bytes
        "" | "b" => 1,
        // kibibytes
        "k" | "kb" | "kib" => 1024,
        // mebibytes
        "m" | "mb" | "mib" => 1024 * 1024,
        // gibibytes
        "g" | "gb" | "gib" => 1024 * 1024 * 1024,
        // tebibytes, for the truly cursed target dirs
        "t" | "tb" | "tib" => 1024_u64.pow(4),
        // anything else, no thanks
        _ => return None,
    };
    // float rounding keeps 1.21 GiB from landing a byte off
    Some((value * multiplier as f64).round() as u64)
}

// bytes to something a human can glance at
pub fn format_size(bytes: u64) -> String {
    // f64 makes the division less fiddly
    let value = bytes as f64;
    // big enough for GiB, two decimals
    if value >= KIB.powi(3) {
        // two decimals so 1.21 GiB stays 1.21 GiB
        format!("{:.2} GiB", value / KIB.powi(3))
    // otherwise MiB, one decimal
    } else if value >= KIB.powi(2) {
        // matches the numbers in the readme
        format!("{:.1} MiB", value / KIB.powi(2))
    // below a MiB, show KiB
    } else if value >= KIB {
        // one decimal is plenty
        format!("{:.1} KiB", value / KIB)
    // tiny files, just print the bytes
    } else {
        format!("{bytes} B")
    }
}

// same formatting, with a sign stuck on the front
pub fn format_change(change: i128) -> String {
    // three cases, three strings
    match change.cmp(&0) {
        // grew
        Ordering::Greater => format!("+{}", format_size(change as u64)),
        // shrank. negate first so format_size sees a positive number
        Ordering::Less => format!("-{}", format_size((-change) as u64)),
        // no change, no sign
        Ordering::Equal => "0 B".to_string(),
    }
}

// parsing and formatting, pinned down
#[cfg(test)]
mod tests {
    // pull the functions in
    use super::*;

    // short and long unit spellings both parse
    #[test]
    fn parses_short_and_long_units() {
        // the flag spelling people actually type
        assert_eq!(parse_size("50m"), Some(50 * 1024 * 1024));
        // with a space and capitals, as in the readme
        assert_eq!(
            parse_size("1.21 GiB"),
            Some((1.21_f64 * 1024.0 * 1024.0 * 1024.0).round() as u64)
        );
        // k works too
        assert_eq!(parse_size("2k"), Some(2048));
        // bare number is bytes
        assert_eq!(parse_size("0"), Some(0));
    }

    // garbage should come back as none, not zero
    #[test]
    fn rejects_nonsense_sizes() {
        // empty
        assert_eq!(parse_size(""), None);
        // letters
        assert_eq!(parse_size("abc"), None);
        // negative
        assert_eq!(parse_size("-1m"), None);
        // unknown unit
        assert_eq!(parse_size("10x"), None);
    }

    // check the thresholds and the signs
    #[test]
    fn formats_human_sizes() {
        // below a KiB
        assert_eq!(format_size(0), "0 B");
        // exactly a KiB
        assert_eq!(format_size(1024), "1.0 KiB");
        // exactly a MiB
        assert_eq!(format_size(1024 * 1024), "1.0 MiB");
        // exactly a GiB
        assert_eq!(format_size(1024_u64.pow(3)), "1.00 GiB");
        // positive change gets a plus
        assert_eq!(format_change(1024 * 1024), "+1.0 MiB");
        // negative change gets a minus
        assert_eq!(format_change(-1024 * 1024), "-1.0 MiB");
        // zero stays plain
        assert_eq!(format_change(0), "0 B");
    }
}
