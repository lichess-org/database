use std::{fmt, str::FromStr};

use anyhow::{Context as _, ensure};

use jiff::tz::TimeZone;
use mongodb::bson::DateTime;

const GRACE_MILLIS: i64 = 22 * 24 * 60 * 60 * 1000;

#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct Month {
    since_epoch: u32,
}

impl Month {
    pub fn from_year_month(year: u32, month: u32) -> Option<Month> {
        if !(1..=12).contains(&month) {
            return None;
        }
        Some(Month {
            since_epoch: year
                .checked_sub(1970)?
                .checked_mul(12)?
                .checked_add(month - 1)?,
        })
    }

    pub fn from_date_time(date_time: DateTime) -> Option<Month> {
        let zoned = date_time.to_jiff().to_zoned(TimeZone::UTC);
        Month::from_year_month(u32::try_from(zoned.year()).ok()?, zoned.month() as u32)
    }

    pub fn year(self) -> u32 {
        self.since_epoch / 12 + 1970
    }

    pub fn month_of_year(self) -> u32 {
        (self.since_epoch % 12) + 1
    }

    pub fn start(self) -> DateTime {
        DateTime::builder()
            .year(self.year() as i32)
            .month(self.month_of_year() as u8)
            .day(1)
            .build()
            .expect("valid month")
    }

    pub fn cutoff(self) -> Option<DateTime> {
        Some(DateTime::from_millis(
            self.next()?.start().timestamp_millis() + GRACE_MILLIS,
        ))
    }

    pub fn prev(self) -> Option<Month> {
        Some(Month {
            since_epoch: self.since_epoch.checked_sub(1)?,
        })
    }

    pub fn next(self) -> Option<Month> {
        Some(Month {
            since_epoch: self.since_epoch.checked_add(1)?,
        })
    }
}

impl fmt::Display for Month {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}", self.year(), self.month_of_year())
    }
}

impl FromStr for Month {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> anyhow::Result<Month> {
        let (year, month) = s.split_once('-').context("expected YYYY-MM")?;
        ensure!(
            year.len() == 4
                && year.bytes().all(|b| b.is_ascii_digit())
                && month.len() == 2
                && month.bytes().all(|b| b.is_ascii_digit()),
            "expected YYYY-MM"
        );
        Month::from_year_month(year.parse()?, month.parse()?).context("month out of range")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cutoff() {
        let month: Month = "2026-11".parse().unwrap();
        assert_eq!(
            month.cutoff(),
            Some(DateTime::parse_rfc3339_str("2026-12-23T00:00:00Z").unwrap())
        );
    }

    #[test]
    fn test_from_str() {
        let month: Month = "2013-01".parse().unwrap();
        assert_eq!(month, Month::from_year_month(2013, 1).unwrap());
        assert_eq!(month.to_string(), "2013-01");
        assert_eq!("2026-12".parse::<Month>().unwrap().to_string(), "2026-12");

        for invalid in [
            "",
            "2013",
            "2013-1",
            "13-01",
            "2013-00",
            "2013-13",
            "1969-12",
            "+013-01",
            "2013-+1",
            "2013-01-01",
            "2013/01",
        ] {
            assert!(invalid.parse::<Month>().is_err(), "{invalid}");
        }
    }
}
