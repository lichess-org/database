use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::File;
use std::iter;
use std::{io, mem};

use mongodb::bson::DateTime;

use crate::input::RawGame;
use crate::output::GameColumns;
use crate::partition::PartitionKey;

pub struct Games {
    unordered: Vec<RawGame>,
    partitions: HashMap<PartitionKey, Partition>,
}

enum Partition {
    Existing,
    Pending { buffer: GameColumns },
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
