use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::File;
use std::iter;
use std::{io, mem};

use mongodb::bson::DateTime;

use crate::month::Month;
use crate::output::GameColumns;
use crate::{
    input::{LilaVariant, Month, RawGame},
    output::Speed,
};

pub struct Games {
    unordered: Vec<RawGame>,
    partitions: HashMap<PartitionKey, Partition>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct PartitionKey {
    variant: LilaVariant,
    month: Month,
    speed: Speed,
}

impl PartitionKey {
    pub fn all_until(until: Month) -> impl Iterator<Item = PartitionKey> {
        iter::successors(Month::from_year_month(2013, 1), |month| month.next())
            .take_while(move |&month| month <= until)
            .flat_map(|month| {
                LilaVariant::ALL.iter().flat_map(move |&variant| {
                    Speed::ALL.iter().map(move |&speed| PartitionKey {
                        variant,
                        month,
                        speed,
                    })
                })
            })
    }
}

enum Partition {
    Existing,
    Pending { buffer: GameColumns },
}

impl Partition {
    fn open(key: PartitionKey) -> anyhow::Result<Partition> {
        let file = match File::create_new(format!(
            "out/{}/{}/year={}/month={}",
            key.variant,
            key.speed,
            key.month.year(),
            key.month.month_of_year()
        )) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                return Ok(Partition::Existing);
            }
            Err(e) => return Err(e.into()),
        };
    }
}

impl Games {
    pub fn max_start(&self) -> DateTime {
        self.unordered
            .iter()
            .map(|g| g.start)
            .max()
            .unwrap_or(DateTime::MIN)
    }

    pub fn prepare(&mut self) {
        self.unordered.sort_unstable_by_key(|g| (g.last_move, g.id));
        let max_start = self.max_start();
        let partition_point = self.unordered.partition_point(|g| g.last_move < max_start);
        let mut rest = self.unordered.split_off(partition_point);
        mem::swap(&mut self.unordered, &mut rest);

        // TODO: assign player ids before sorting
        rest.sort_unstable_by_key(|g| (/* month, variant, speed, */ g.last_move, g.id));
        self.ordered.extend(rest.into_iter());
    }
}
