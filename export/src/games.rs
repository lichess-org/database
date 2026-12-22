use std::{
    collections::{HashMap, hash_map::Entry},
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use anyhow::Context as _;
use mongodb::bson::DateTime;
use parquet::arrow::ArrowWriter;

use crate::{
    input::RawGame,
    month::Month,
    output::{Game, GameColumns},
    partition::PartitionKey,
    players::Players,
};

const MIN_ROUTE_THRESHOLD: usize = 100_000;

pub struct Games {
    out: PathBuf,
    unordered: Vec<RawGame>,
    max_start: DateTime,
    route_threshold: usize,
    partitions: HashMap<PartitionKey, Partition>,
}

impl Games {
    pub fn new(out: PathBuf) -> Games {
        Games {
            out,
            unordered: Vec::new(),
            max_start: DateTime::MIN,
            route_threshold: MIN_ROUTE_THRESHOLD,
            partitions: HashMap::new(),
        }
    }

    pub fn push_batch(&mut self, batch: Vec<RawGame>, players: &mut Players) -> anyhow::Result<()> {
        for game in batch {
            self.max_start = self.max_start.max(game.start);
            self.unordered.push(game);
        }
        if self.unordered.len() >= self.route_threshold {
            self.route(self.max_start, players)?;
            self.route_threshold = MIN_ROUTE_THRESHOLD.max(2 * self.unordered.len());
        }
        Ok(())
    }

    pub fn finish(&mut self, scan_until: DateTime, players: &mut Players) -> anyhow::Result<()> {
        self.route(scan_until, players)
    }

    fn route(&mut self, watermark: DateTime, players: &mut Players) -> anyhow::Result<()> {
        self.unordered
            .sort_unstable_by_key(|game| (game.last_move, game.id));
        let rest = self.unordered.split_off(
            self.unordered
                .partition_point(|game| game.last_move < watermark),
        );
        let ready = std::mem::replace(&mut self.unordered, rest);

        for raw in ready {
            let Some(game) = convert(raw, players) else {
                continue;
            };
            let key = partition_key(&game)?;
            let partition = match self.partitions.entry(key) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => entry.insert(Partition::open(&self.out, key)?),
            };
            partition.push(&game);
        }
        Ok(())
    }
}

fn convert(_raw: RawGame, _players: &mut Players) -> Option<Game> {
    todo!()
}

fn partition_key(game: &Game) -> anyhow::Result<PartitionKey> {
    Ok(PartitionKey {
        month: Month::from_date_time(game.last_move).context("last move before 1970")?,
        variant: game.variant,
        speed: game.speed,
    })
}

enum Partition {
    Existing,
    Open { buffer: GameColumns, target: Target },
}

impl Partition {
    fn open(out: &Path, key: PartitionKey) -> anyhow::Result<Partition> {
        if key.exists(out)? {
            return Ok(Partition::Existing);
        }
        Ok(Partition::Open {
            buffer: GameColumns::new(),
            target: Target::create(out, key)?,
        })
    }

    fn push(&mut self, game: &Game) {
        match self {
            Partition::Existing => {}
            Partition::Open { buffer, .. } => buffer.push(game),
        }
    }
}

struct Target {
    staging: PathBuf,
    dir: PathBuf,
    next_part: u32,
    writer: Option<ArrowWriter<File>>,
}

impl Target {
    fn create(out: &Path, key: PartitionKey) -> io::Result<Target> {
        let staging = key.dir(&out.join(".staging"));
        match fs::remove_dir_all(&staging) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        fs::create_dir_all(&staging)?;
        Ok(Target {
            staging,
            dir: key.dir(out),
            next_part: 0,
            writer: None,
        })
    }
}
