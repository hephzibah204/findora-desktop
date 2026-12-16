//! Search-syntax parsing. The frontend sends the raw query string;
//! Rust parses it here so there is exactly one interpretation.
//!
//! Supported tokens (anything else is a free-text term):
//!   type:video        category filter (aliases in classify.rs)
//!   ext:pdf           exact extension
//!   size:>500mb       size comparison; units b/kb/mb/gb, ops > >= < <= =
//!   date:2026         modified in that year
//!   date:2026-12      modified in that month
//!   folder:Downloads  path contains that folder name

use crate::classify::category_for_type_filter;

#[derive(Debug, Default, PartialEq)]
pub struct ParsedQuery {
    pub terms: Vec<String>,
    pub category: Option<String>,
    pub extension: Option<String>,
    pub size_op: Option<&'static str>,
    pub size_bytes: Option<i64>,
    /// Inclusive unix-second range for the modified date.
    pub modified_from: Option<i64>,
    pub modified_to: Option<i64>,
    pub folder: Option<String>,
}

fn parse_size(value: &str) -> Option<(&'static str, i64)> {
    let (op, rest) = if let Some(r) = value.strip_prefix(">=") {
        (">=", r)
    } else if let Some(r) = value.strip_prefix("<=") {
        ("<=", r)
    } else if let Some(r) = value.strip_prefix('>') {
        (">", r)
    } else if let Some(r) = value.strip_prefix('<') {
        ("<", r)
    } else if let Some(r) = value.strip_prefix('=') {
        ("=", r)
    } else {
        (">=", value)
    };
    let lower = rest.to_ascii_lowercase();
    let (number, multiplier) = if let Some(n) = lower.strip_suffix("gb") {
        (n, 1024_i64 * 1024 * 1024)
    } else if let Some(n) = lower.strip_suffix("mb") {
        (n, 1024_i64 * 1024)
    } else if let Some(n) = lower.strip_suffix("kb") {
        (n, 1024_i64)
    } else if let Some(n) = lower.strip_suffix('b') {
        (n, 1_i64)
    } else {
        (lower.as_str(), 1_i64)
    };
    let amount: f64 = number.parse().ok()?;
    if amount < 0.0 {
        return None;
    }
    Some((op, (amount * multiplier as f64) as i64))
}

/// Days since unix epoch for a civil date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn parse_date(value: &str) -> Option<(i64, i64)> {
    let mut parts = value.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    if !(1970..=2100).contains(&year) {
        return None;
    }
    match parts.next() {
        None => {
            let from = days_from_civil(year, 1, 1) * 86_400;
            let to = days_from_civil(year + 1, 1, 1) * 86_400 - 1;
            Some((from, to))
        }
        Some(month_str) => {
            let month: i64 = month_str.parse().ok()?;
            if !(1..=12).contains(&month) {
                return None;
            }
            let from = days_from_civil(year, month, 1) * 86_400;
            let (ny, nm) = if month == 12 {
                (year + 1, 1)
            } else {
                (year, month + 1)
            };
            let to = days_from_civil(ny, nm, 1) * 86_400 - 1;
            Some((from, to))
        }
    }
}

pub fn parse_query(input: &str) -> ParsedQuery {
    let mut parsed = ParsedQuery::default();
    for token in input.split_whitespace() {
        let mut handled = true;
        if let Some((key, value)) = token.split_once(':') {
            match key.to_ascii_lowercase().as_str() {
                "type" => match category_for_type_filter(value) {
                    Some(cat) => parsed.category = Some(cat.to_string()),
                    None => handled = false,
                },
                "ext" => {
                    parsed.extension = Some(value.trim_start_matches('.').to_ascii_lowercase())
                }
                "size" => match parse_size(value) {
                    Some((op, bytes)) => {
                        parsed.size_op = Some(op);
                        parsed.size_bytes = Some(bytes);
                    }
                    None => handled = false,
                },
                "date" => match parse_date(value) {
                    Some((from, to)) => {
                        parsed.modified_from = Some(from);
                        parsed.modified_to = Some(to);
                    }
                    None => handled = false,
                },
                "folder" => parsed.folder = Some(value.to_string()),
                _ => handled = false,
            }
        } else {
            handled = false;
        }
        if !handled {
            parsed.terms.push(token.to_string());
        }
    }
    parsed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_terms_pass_through() {
        let q = parse_query("school fees receipt");
        assert_eq!(q.terms, vec!["school", "fees", "receipt"]);
        assert_eq!(q.category, None);
    }

    #[test]
    fn filters_parse() {
        let q = parse_query("type:video ext:MP4 folder:Downloads lesson");
        assert_eq!(q.category.as_deref(), Some("videos"));
        assert_eq!(q.extension.as_deref(), Some("mp4"));
        assert_eq!(q.folder.as_deref(), Some("Downloads"));
        assert_eq!(q.terms, vec!["lesson"]);
    }

    #[test]
    fn size_filter_units_and_ops() {
        let q = parse_query("size:>500mb");
        assert_eq!(q.size_op, Some(">"));
        assert_eq!(q.size_bytes, Some(500 * 1024 * 1024));
        let q = parse_query("size:<=2gb");
        assert_eq!(q.size_op, Some("<="));
        assert_eq!(q.size_bytes, Some(2 * 1024 * 1024 * 1024));
        // Invalid size falls back to a search term, never a crash.
        let q = parse_query("size:>banana");
        assert_eq!(q.size_bytes, None);
        assert_eq!(q.terms, vec!["size:>banana"]);
    }

    #[test]
    fn date_year_and_month_ranges() {
        let q = parse_query("date:2026");
        // 2026-01-01T00:00:00Z .. 2026-12-31T23:59:59Z
        assert_eq!(q.modified_from, Some(1_767_225_600));
        assert_eq!(q.modified_to, Some(1_798_761_599));
        let q = parse_query("date:2026-12");
        assert_eq!(q.modified_from, Some(1_796_083_200));
        assert_eq!(q.modified_to, Some(1_798_761_599));
        let q = parse_query("date:2026-13");
        assert_eq!(q.modified_from, None);
    }

    #[test]
    fn unknown_keys_are_terms() {
        let q = parse_query("note:hello");
        assert_eq!(q.terms, vec!["note:hello"]);
    }
}
