use std::fmt;

use jiff::tz::TimeZone;
use mongodb::bson::DateTime;

#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct Month {
    since_epoch: u32,
}

impl Month {
    pub fn from_year_month(year: u32, month: u32) -> Option<Month> {
        if month < 1 || month > 12 {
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
