use std::{
    collections::{HashMap, hash_map::Entry},
    fmt,
    fs::{self, File},
    io, iter,
    path::{Path, PathBuf},
};

use anyhow::Context as _;
use mongodb::bson::DateTime;
use parquet::arrow::ArrowWriter;
use serde::{Deserialize, Serialize};
use shakmaty::{
    ByColor, Color, EnPassantMode, KnownOutcome,
    fen::Fen,
    variant::{Variant, VariantPosition},
};

use crate::{
    input::{Centis, Clock, GameId, LilaStatus, LilaVariant, Moves, Ply, RawGame, Speed},
    issues,
    month::Month,
    output::{Game, GameColumns, ROW_GROUP_SIZE, Termination},
    players::{Players, PlayersFingerprint},
    replay,
};

const MIN_ROUTE_THRESHOLD: usize = 100_000;

const MAX_FILE_SIZE: usize = 1 << 30;

pub struct Games {
    out: PathBuf,
    unordered: Vec<RawGame>,
    unfinished: Vec<GameId>,
    max_start: DateTime,
    route_threshold: usize,
    partitions: HashMap<PartitionKey, Partition>,
    next_close: Month,
    until: Month,
}

impl Games {
    pub fn new(out: PathBuf, from: Month, until: Month) -> Games {
        Games {
            out,
            unordered: Vec::new(),
            unfinished: Vec::new(),
            max_start: DateTime::MIN,
            route_threshold: MIN_ROUTE_THRESHOLD,
            partitions: HashMap::new(),
            next_close: from,
            until,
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
        self.route(scan_until, players)?;
        debug_assert!(self.partitions.is_empty());
        Ok(())
    }

    fn route(&mut self, watermark: DateTime, players: &mut Players) -> anyhow::Result<()> {
        self.unordered
            .sort_unstable_by_key(|game| (game.last_move, game.id));

        while self.next_close <= self.until {
            let boundary = self.next_close.next().context("month overflow")?;
            if boundary.start() > watermark {
                break;
            }
            self.route_until(boundary.start(), players)?;
            players
                .commit(&self.out)
                .context("failed to write players.parquet")?;
            self.close_month(self.next_close)?;
            self.next_close = boundary;
            self.commit_state(players)
                .with_context(|| format!("failed to write state for {}", self.next_close))?;
        }

        self.route_until(watermark, players)
    }

    fn route_until(&mut self, until: DateTime, players: &mut Players) -> anyhow::Result<()> {
        let ready = self
            .unordered
            .partition_point(|game| game.last_move < until);
        for raw in self.unordered.drain(..ready) {
            if matches!(raw.status, LilaStatus::Created | LilaStatus::Started) {
                self.unfinished.push(raw.id);
                continue;
            }
            let id = raw.id;
            let month = Month::from_date_time(raw.last_move)
                .with_context(|| format!("last move of game {id} out of range"))?;
            if month < self.next_close {
                continue;
            }
            let Some(game) = convert(raw, month, players)
                .with_context(|| format!("failed to convert game {id}"))?
            else {
                continue;
            };
            let key = PartitionKey {
                month,
                variant: game.variant,
                speed: game.speed(),
            };
            let partition = match self.partitions.entry(key) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => entry.insert(
                    Partition::open(&self.out, key)
                        .with_context(|| format!("failed to open partition {key}"))?,
                ),
            };
            partition
                .push(&game)
                .with_context(|| format!("failed to write partition {key}"))?;
        }
        Ok(())
    }

    fn commit_state(&self, players: &Players) -> anyhow::Result<()> {
        let boundary = self.next_close.start();
        let state = State {
            players: players.fingerprint(),
            unfinished: self
                .unfinished
                .iter()
                .copied()
                .chain(
                    self.unordered
                        .iter()
                        .filter(|game| game.start < boundary)
                        .map(|game| game.id),
                )
                .collect(),
        };
        let bytes = postcard::to_vec(&VersionedState::V1(state))?;

        let staging = self.out.join(".staging");
        fs::create_dir_all(&staging)?;
        let staged = staging.join(state_file_name(self.next_close));
        let mut file = File::create(&staged)?;
        io::Write::write_all(&mut file, &bytes)?;
        file.sync_all()?;

        let dir = self.out.join(".state");
        fs::create_dir_all(&dir)?;
        fs::rename(&staged, dir.join(state_file_name(self.next_close)))?;
        File::open(&dir)?.sync_all()?;
        Ok(())
    }

    fn close_month(&mut self, month: Month) -> anyhow::Result<()> {
        for key in PartitionKey::all_of(month) {
            if let Some(partition) = self.partitions.remove(&key) {
                partition
                    .close()
                    .with_context(|| format!("failed to close partition {key}"))?;
            }
        }
        Ok(())
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct State {
    pub players: PlayersFingerprint,
    pub unfinished: Vec<GameId>,
}

#[derive(Serialize, Deserialize)]
enum VersionedState {
    V1(State),
}

fn state_file_name(month: Month) -> String {
    format!("{month}.postcard")
}

fn first_month() -> Month {
    Month::from_year_month(2013, 1).expect("valid month")
}

pub fn first_missing(out: &Path, until: Month) -> anyhow::Result<Option<Month>> {
    let months = iter::successors(Some(first_month()), |month| month.next())
        .take_while(|&month| month <= until);
    for month in months {
        let next = month.next().context("month overflow")?;
        if !out
            .join(".state")
            .join(state_file_name(next))
            .try_exists()?
        {
            return Ok(Some(month));
        }
    }
    Ok(None)
}

pub fn load_state(out: &Path, month: Month) -> anyhow::Result<State> {
    let path = out.join(".state").join(state_file_name(month));
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound && month == first_month() => {
            return Ok(State::default());
        }
        Err(err) => return Err(err).with_context(|| format!("failed to read {}", path.display())),
    };
    let (VersionedState::V1(state), rest) = postcard::take_from_bytes(&bytes)
        .with_context(|| format!("failed to decode {}", path.display()))?;
    anyhow::ensure!(rest.is_empty(), "trailing bytes in {}", path.display());
    Ok(state)
}

fn convert(raw: RawGame, month: Month, players: &mut Players) -> anyhow::Result<Option<Game>> {
    if raw.variant == LilaVariant::FromPosition {
        return Ok(None);
    }
    let Some(termination) = Termination::from_status(raw.status) else {
        return Ok(None);
    };
    let (Some(white), Some(black)) = (raw.user_id(Color::White), raw.user_id(Color::Black)) else {
        return Ok(None);
    };
    let user_ids = ByColor { white, black };
    let result = KnownOutcome::from_winner(raw.winner());
    let pos = raw.initial_position()?;
    let fen = exported_fen(raw.variant, &pos);
    let replayed = match raw.moves()? {
        Moves::Sans(sans) => replay::replay(pos, &sans, result),
        Moves::Huffman(moves) => replay::replay(pos, &moves, result),
    };
    let clock_history = raw.clock_history()?;
    let plies = raw.plies()?;
    let cutoff = month.cutoff().context("month overflow")?;
    let analysis = raw
        .analysis
        .as_ref()
        .filter(|analysis| raw.analysed && analysis.date < cutoff);
    let evals = analysis.map(|analysis| analysis.aligned(raw.start_ply, plies));
    let issues = issues::detect(
        &raw,
        plies,
        user_ids,
        clock_history.as_ref(),
        analysis.zip(evals.as_deref()),
        replayed.issues,
    );
    let clocks = raw
        .clock
        .zip(clock_history.as_ref())
        .and_then(|(clock, history)| clocks(clock, history, raw.start_ply, plies));
    let (eval_cp, eval_mate) = evals
        .as_deref()
        .map(|evals| evals.iter().map(|eval| (eval.cp, eval.mate)).unzip())
        .unzip();
    Ok(Some(Game {
        id: raw.id,
        variant: raw.variant,
        player_id: user_ids.map(|user_id| players.assign_id(user_id)),
        bot: user_ids.map(|user_id| players.is_bot(user_id)),
        rating: ByColor::new_with(|color| raw.player(color).rating()),
        rating_diff: ByColor::new_with(|color| raw.player(color).rating_diff()),
        berserk: ByColor::new_with(|color| raw.player(color).berserked()),
        result,
        termination,
        start: truncate_to_seconds(raw.start),
        last_move: truncate_to_seconds(raw.last_move),
        clock: raw.clock,
        fen,
        plies,
        draw_offers: raw.normalized_draw_offers(),
        issues,
        moves: replayed.moves,
        eval_cp,
        eval_mate,
        clocks,
        arena_id: raw.arena_id,
        swiss_id: raw.swiss_id,
    }))
}

fn clocks(
    clock: Clock,
    history: &ByColor<Vec<Centis>>,
    start_ply: Ply,
    plies: u16,
) -> Option<Vec<Option<i32>>> {
    let start_color = Color::from_white(start_ply.0.is_multiple_of(2));
    let initial = i32::try_from(clock.limit_seconds).ok()?;
    let increment = i32::from(clock.increment_seconds);
    let spent = |ply: usize, increment: i32| {
        let color = if ply.is_multiple_of(2) {
            start_color
        } else {
            !start_color
        };
        let side = history.get(color);
        let index = ply / 2;
        let current = side.get(index)?.round_seconds();
        let previous = match index.checked_sub(1) {
            Some(previous) => side[previous].round_seconds(),
            None => initial,
        };
        Some(previous - current + increment)
    };
    let mut clocks = (0..usize::from(plies))
        .map(|ply| spent(ply, increment).map(Some))
        .collect::<Option<Vec<_>>>()?;
    clocks.push(spent(usize::from(plies), 0));
    Some(clocks)
}

fn exported_fen(variant: LilaVariant, pos: &VariantPosition) -> Option<String> {
    let fen = Fen::from_position(pos, EnPassantMode::Legal);
    (Variant::from(variant) != Variant::Chess || fen != Fen::default()).then(|| fen.to_string())
}

fn truncate_to_seconds(date_time: DateTime) -> DateTime {
    let millis = date_time.timestamp_millis();
    DateTime::from_millis(millis - millis.rem_euclid(1000))
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct PartitionKey {
    pub month: Month,
    pub variant: LilaVariant,
    pub speed: Speed,
}

impl PartitionKey {
    fn all_of(month: Month) -> impl Iterator<Item = PartitionKey> {
        LilaVariant::ALL.into_iter().flat_map(move |variant| {
            Speed::ALL.into_iter().map(move |speed| PartitionKey {
                month,
                variant,
                speed,
            })
        })
    }

    fn dir(self, out: &Path) -> PathBuf {
        out.join("games")
            .join(self.variant.as_str())
            .join(self.speed.as_str())
            .join(format!("year={:04}", self.month.year()))
            .join(format!("month={:02}", self.month.month_of_year()))
    }
}

impl fmt::Display for PartitionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.dir(Path::new("")).display().fmt(f)
    }
}

struct Partition {
    buffer: GameColumns,
    target: Target,
}

impl Partition {
    fn open(out: &Path, key: PartitionKey) -> anyhow::Result<Partition> {
        Ok(Partition {
            buffer: GameColumns::new(),
            target: Target::create(out, key)?,
        })
    }

    fn push(&mut self, game: &Game) -> anyhow::Result<()> {
        self.buffer.push(game);
        if self.buffer.len() >= ROW_GROUP_SIZE {
            self.target.write_row_group(&mut self.buffer)?;
        }
        Ok(())
    }

    fn close(mut self) -> anyhow::Result<()> {
        if !self.buffer.is_empty() {
            self.target.write_row_group(&mut self.buffer)?;
        }
        self.target.commit()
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

    fn write_row_group(&mut self, buffer: &mut GameColumns) -> anyhow::Result<()> {
        let writer = match &mut self.writer {
            Some(writer) => writer,
            None => {
                let file = File::create_new(
                    self.staging
                        .join(format!("part-{:04}.parquet", self.next_part)),
                )?;
                self.next_part += 1;
                self.writer.insert(ArrowWriter::try_new(
                    file,
                    GameColumns::schema(),
                    Some(GameColumns::writer_properties()),
                )?)
            }
        };
        writer.write(&buffer.take_record_batch())?;
        writer.flush()?;
        if writer.bytes_written() >= MAX_FILE_SIZE {
            self.finish_file()?;
        }
        Ok(())
    }

    fn finish_file(&mut self) -> anyhow::Result<()> {
        if let Some(writer) = self.writer.take() {
            writer.into_inner()?.sync_all()?;
        }
        Ok(())
    }

    fn commit(mut self) -> anyhow::Result<()> {
        self.finish_file()?;
        File::open(&self.staging)?.sync_all()?;
        let parent = self.dir.parent().context("partition without parent")?;
        fs::create_dir_all(parent)?;
        match fs::remove_dir_all(&self.dir) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
        fs::rename(&self.staging, &self.dir)?;
        File::open(parent)?.sync_all()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_exported_fen() {
        let pos = |variant: LilaVariant, fen: Option<&str>| match fen {
            None => VariantPosition::new(variant.into()),
            Some(fen) => VariantPosition::from_setup(
                variant.into(),
                fen.parse::<Fen>().unwrap().into_setup(),
                shakmaty::CastlingMode::Chess960,
            )
            .unwrap(),
        };
        let initial = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
        assert_eq!(
            exported_fen(LilaVariant::Standard, &pos(LilaVariant::Standard, None)),
            None
        );
        assert_eq!(
            exported_fen(
                LilaVariant::Standard,
                &pos(LilaVariant::Standard, Some(initial))
            ),
            None
        );
        assert_eq!(
            exported_fen(
                LilaVariant::Standard,
                &pos(
                    LilaVariant::Standard,
                    Some("4k3/8/8/8/8/8/4P3/4K3 b - - 0 7")
                )
            )
            .as_deref(),
            Some("4k3/8/8/8/8/8/4P3/4K3 b - - 0 7")
        );
        assert_eq!(
            exported_fen(
                LilaVariant::Standard,
                &pos(
                    LilaVariant::Standard,
                    Some("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1")
                )
            )
            .as_deref(),
            Some("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1")
        );
        assert_eq!(
            exported_fen(LilaVariant::Chess960, &pos(LilaVariant::Chess960, None)),
            None
        );
        assert_eq!(
            exported_fen(
                LilaVariant::Chess960,
                &pos(
                    LilaVariant::Chess960,
                    Some("bbnrkrqn/pppppppp/8/8/8/8/PPPPPPPP/BBNRKRQN w DFdf - 0 1")
                )
            )
            .as_deref(),
            Some("bbnrkrqn/pppppppp/8/8/8/8/PPPPPPPP/BBNRKRQN w KQkq - 0 1")
        );
        assert_eq!(
            exported_fen(LilaVariant::Atomic, &pos(LilaVariant::Atomic, None)).as_deref(),
            Some(initial)
        );
    }

    #[test]
    fn test_clocks() {
        let clock = Clock {
            limit_seconds: 180,
            increment_seconds: 2,
        };
        let history = |white: &[i32], black: &[i32]| ByColor {
            white: white.iter().copied().map(Centis).collect(),
            black: black.iter().copied().map(Centis).collect(),
        };
        assert_eq!(
            clocks(clock, &history(&[18000, 17000], &[18000, 17800]), Ply(0), 3),
            Some(vec![Some(2), Some(2), Some(12), Some(2)])
        );
        assert_eq!(
            clocks(clock, &history(&[18000, 17000], &[18000]), Ply(0), 3),
            Some(vec![Some(2), Some(2), Some(12), None])
        );
        assert_eq!(
            clocks(clock, &history(&[18000, 0], &[18000, 17000]), Ply(1), 3),
            Some(vec![Some(2), Some(2), Some(12), Some(180)])
        );
        assert_eq!(clocks(clock, &history(&[18000], &[18000]), Ply(0), 3), None);
        assert_eq!(
            clocks(clock, &history(&[18000], &[]), Ply(0), 0),
            Some(vec![Some(0)])
        );
    }
}
