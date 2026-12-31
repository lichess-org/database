use serde::{Deserialize, Serialize};

use crate::{input::LilaVariant, month::Month, output::Game};

const TEMPLATE: &str = include_str!("../README.out.md");

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stats {
    games: u64,
    analysed: u64,
    standard: u64,
}

impl Stats {
    pub fn add(&mut self, game: &Game) {
        self.games += 1;
        self.analysed += u64::from(game.eval_cp.is_some());
        self.standard += u64::from(game.variant == LilaVariant::Standard);
    }

    pub fn readme(self, last_month: Month) -> String {
        TEMPLATE
            .replace("{SIZE_CATEGORY}", size_category(self.games))
            .replace("{NUM_GAMES}", &thousands(self.games))
            .replace("{LAST_MONTH}", &last_month.to_string())
            .replace("{ANALYSED_PCT}", &percent(self.analysed, self.games))
            .replace("{STANDARD_PCT}", &percent(self.standard, self.games))
    }
}

fn size_category(n: u64) -> &'static str {
    match n {
        0..1_000 => "n<1K",
        1_000..10_000 => "1K<n<10K",
        10_000..100_000 => "10K<n<100K",
        100_000..1_000_000 => "100K<n<1M",
        1_000_000..10_000_000 => "1M<n<10M",
        10_000_000..100_000_000 => "10M<n<100M",
        100_000_000..1_000_000_000 => "100M<n<1B",
        1_000_000_000..10_000_000_000 => "1B<n<10B",
        10_000_000_000..100_000_000_000 => "10B<n<100B",
        100_000_000_000..1_000_000_000_000 => "100B<n<1T",
        _ => "n>1T",
    }
}

fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.char_indices() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

fn percent(part: u64, total: u64) -> String {
    format!("{:.1}%", part as f64 * 100.0 / total.max(1) as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_readme() {
        let readme = Stats {
            games: 9_876_543_210,
            analysed: 987_654_321,
            standard: 9_699_999_999,
        }
        .readme("2026-11".parse().unwrap());
        assert!(readme.starts_with("---\n"));
        assert!(readme.contains("\n- 1B<n<10B\n"));
        assert!(readme.contains("**9,876,543,210**"));
        assert!(readme.contains("**2026-11**"));
        assert!(readme.contains("**10.0%**"));
        assert!(readme.contains("**98.2%**"));
        assert!(
            !readme
                .split('{')
                .skip(1)
                .any(|rest| { rest.starts_with(|c: char| c.is_ascii_uppercase()) })
        );
    }

    #[test]
    fn test_thousands() {
        for (n, expected) in [
            (0, "0"),
            (999, "999"),
            (1_000, "1,000"),
            (12_345, "12,345"),
            (123_456, "123,456"),
            (1_002_003, "1,002,003"),
        ] {
            assert_eq!(thousands(n), expected);
        }
    }

    #[test]
    fn test_percent() {
        assert_eq!(percent(0, 0), "0.0%");
        assert_eq!(percent(1, 3), "33.3%");
        assert_eq!(percent(3, 3), "100.0%");
    }
}
