use std::{
    fmt, io, iter,
    path::{Path, PathBuf},
};

use crate::{input::LilaVariant, month::Month, output::Speed};

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct PartitionKey {
    pub month: Month,
    pub variant: LilaVariant,
    pub speed: Speed,
}

impl PartitionKey {
    fn all_until(until: Month) -> impl Iterator<Item = PartitionKey> {
        iter::successors(Month::from_year_month(2013, 1), |month| month.next())
            .take_while(move |&month| month <= until)
            .flat_map(|month| {
                LilaVariant::ALL.iter().flat_map(move |&variant| {
                    Speed::ALL.iter().map(move |&speed| PartitionKey {
                        month,
                        variant,
                        speed,
                    })
                })
            })
    }

    pub fn first_missing(out: &Path, until: Month) -> io::Result<Option<PartitionKey>> {
        for key in PartitionKey::all_until(until) {
            if !key.exists(out)? {
                return Ok(Some(key));
            }
        }
        Ok(None)
    }

    pub fn dir(&self, out: &Path) -> PathBuf {
        out.join("games")
            .join(self.variant.as_str())
            .join(self.speed.as_str())
            .join(format!("year={:04}", self.month.year()))
            .join(format!("month={:02}", self.month.month_of_year()))
    }

    pub fn exists(&self, out: &Path) -> io::Result<bool> {
        self.dir(out).try_exists()
    }
}

impl fmt::Display for PartitionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.dir(Path::new("")).display().fmt(f)
    }
}
