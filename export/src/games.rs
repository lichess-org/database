use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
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
    input::{Centis, Clock, Eval, GameId, LilaStatus, LilaVariant, Moves, Ply, RawGame, Speed},
    issues,
    month::Month,
    output::{Game, GameColumns, Termination},
    players::{Players, PlayersFingerprint},
    readme::Stats,
    replay,
};

const MIN_ROUTE_THRESHOLD: usize = 100_000;

const WRITE_BATCH_SIZE: usize = 1 << 14;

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
    stats: Stats,
}

impl Games {
    pub fn new(out: PathBuf, from: Month, until: Month, stats: Stats) -> Games {
        Games {
            out,
            unordered: Vec::new(),
            unfinished: Vec::new(),
            max_start: DateTime::MIN,
            route_threshold: MIN_ROUTE_THRESHOLD,
            partitions: HashMap::new(),
            next_close: from,
            until,
            stats,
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
            .sort_unstable_by_key(|game| (game.last_move(), game.id));

        while self.next_close <= self.until {
            let boundary = self.next_close.next().context("month overflow")?;
            if boundary.start() > watermark {
                break;
            }
            self.route_until(boundary.start(), players)?;
            players
                .commit(&self.out)
                .context("failed to write players.parquet")?;
            let closed = self.next_close;
            self.close_month(closed)?;
            write_atomic(
                &self.out,
                Path::new("README.md"),
                self.stats.readme().as_bytes(),
            )
            .context("failed to write README.md")?;
            self.next_close = boundary;
            self.commit_state(players)
                .with_context(|| format!("failed to write state for {}", self.next_close))?;
            println!("exported {closed}");
        }

        self.route_until(watermark, players)
    }

    fn route_until(&mut self, until: DateTime, players: &mut Players) -> anyhow::Result<()> {
        let ready = self
            .unordered
            .partition_point(|game| game.last_move() < until);
        for raw in self.unordered.drain(..ready) {
            if matches!(raw.status, LilaStatus::Created | LilaStatus::Started) {
                self.unfinished.push(raw.id);
                continue;
            }
            let id = raw.id;
            let month = Month::from_date_time(raw.last_move())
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
            self.stats.add(&game);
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
            stats: self.stats,
        };
        let bytes = postcard::to_vec(&VersionedState::V1(state))?;
        create_dir_all_durable(&self.out.join(".state"))?;
        write_atomic(
            &self.out,
            &Path::new(".state").join(state_file_name(self.next_close)),
            &bytes,
        )?;
        Ok(())
    }

    fn close_month(&mut self, month: Month) -> anyhow::Result<()> {
        let mut written = HashSet::new();
        for (key, partition) in self.partitions.extract_if(|key, _| key.month == month) {
            partition
                .close()
                .with_context(|| format!("failed to close partition {key}"))?;
            written.insert(key.dir(Path::new("")));
        }
        remove_stale_partitions(&self.out, month, &written)
            .with_context(|| format!("failed to remove stale partitions of {month}"))
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct State {
    pub players: PlayersFingerprint,
    pub unfinished: Vec<GameId>,
    pub stats: Stats,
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
    let plies = raw.plies()?;
    let mut issues = Vec::new();
    let replayed = match raw.moves(&mut issues)? {
        Moves::Sans(sans) => replay::replay(pos, &sans, plies, result),
        Moves::Huffman(moves) => replay::replay(pos, &moves, plies, result),
    };
    issues.extend(replayed.issues);
    let clock_history = raw.clock_history()?;
    let cutoff = month.cutoff().context("month overflow")?;
    let analysis = raw
        .analysis
        .as_ref()
        .filter(|analysis| raw.analysed && analysis.date < cutoff);
    let mut evals = analysis.map(|analysis| analysis.aligned(raw.start_ply, plies));
    if replayed.won_or_lost
        && let Some(last) = evals.as_mut().and_then(|evals| evals.last_mut())
    {
        *last = Eval::default();
    }
    let issues = issues::detect(
        &raw,
        plies,
        user_ids,
        clock_history.as_ref(),
        analysis.zip(evals.as_deref()),
        issues,
    );
    let berserk = ByColor::new_with(|color| raw.player(color).berserked());
    let move_times = raw
        .clock
        .zip(clock_history.as_ref())
        .and_then(|(clock, history)| move_times(clock, history, berserk, raw.start_ply, plies));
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
        berserk,
        result,
        termination,
        start: truncate_to_seconds(raw.start),
        last_move: truncate_to_seconds(raw.last_move()),
        clock: raw.clock,
        fen,
        plies,
        draw_offers: raw.normalized_draw_offers(),
        issues,
        moves: replayed.moves,
        eval_cp,
        eval_mate,
        move_times,
        arena_id: raw.arena_id,
        swiss_id: raw.swiss_id,
    }))
}

fn move_times(
    clock: Clock,
    history: &ByColor<Vec<Centis>>,
    berserk: ByColor<bool>,
    start_ply: Ply,
    plies: u16,
) -> Option<Vec<Option<i32>>> {
    let plies = usize::from(plies);
    let start_color = Color::from_white(start_ply.0.is_multiple_of(2));
    let turn = |ply: usize| {
        if ply.is_multiple_of(2) {
            start_color
        } else {
            !start_color
        }
    };
    let clock_difference = |ply: usize| {
        let color = turn(ply);
        let side = history.get(color);
        let index = ply / 2;
        let current = side.get(index)?;
        let previous = match index.checked_sub(1) {
            Some(previous) => side[previous],
            None => clock.initial(*berserk.get(color)),
        };
        Some(previous.round_seconds() - current.round_seconds())
    };
    let final_turn = clock_difference(plies);
    let mut move_times = Vec::with_capacity(plies + 1);
    for ply in 0..plies {
        let ends_game = ply + 1 == plies && final_turn.is_none();
        let increment = if ends_game || *berserk.get(turn(ply)) {
            0
        } else {
            i32::from(clock.increment_seconds)
        };
        move_times.push(Some(clock_difference(ply)? + increment));
    }
    move_times.push(final_turn);
    Some(move_times)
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
    fn dir(self, out: &Path) -> PathBuf {
        out.join("games")
            .join(self.variant.as_str())
            .join(self.speed.as_str())
            .join(month_path(self.month))
    }
}

fn month_path(month: Month) -> PathBuf {
    Path::new(&format!("year={:04}", month.year()))
        .join(format!("month={:02}", month.month_of_year()))
}

fn write_atomic(out: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let staging = out.join(".staging");
    fs::create_dir_all(&staging)?;
    let staged = staging.join(path.file_name().expect("file name"));
    let mut file = File::create(&staged)?;
    io::Write::write_all(&mut file, bytes)?;
    file.sync_all()?;
    let target = out.join(path);
    fs::rename(&staged, &target)?;
    File::open(target.parent().expect("parent directory"))?.sync_all()
}

pub fn create_dir_all_durable(dir: &Path) -> io::Result<()> {
    if dir.try_exists()? {
        return Ok(());
    }
    let parent = match dir.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    create_dir_all_durable(parent)?;
    match fs::create_dir(dir) {
        Ok(()) => File::open(parent)?.sync_all(),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(err) => Err(err),
    }
}

fn remove_stale_partitions(out: &Path, month: Month, written: &HashSet<PathBuf>) -> io::Result<()> {
    let variants = match fs::read_dir(out.join("games")) {
        Ok(variants) => variants,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    for variant in variants {
        let variant = variant?;
        if !variant.file_type()?.is_dir() {
            continue;
        }
        for speed in fs::read_dir(variant.path())? {
            let speed = speed?;
            if !speed.file_type()?.is_dir() {
                continue;
            }
            let relative = Path::new("games")
                .join(variant.file_name())
                .join(speed.file_name())
                .join(month_path(month));
            let dir = out.join(&relative);
            if !written.contains(&relative) && dir.try_exists()? {
                fs::remove_dir_all(&dir)?;
                File::open(dir.parent().expect("year directory"))?.sync_all()?;
            }
        }
    }
    Ok(())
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
        if self.buffer.len() >= WRITE_BATCH_SIZE {
            self.target.write(&mut self.buffer)?;
        }
        Ok(())
    }

    fn close(mut self) -> anyhow::Result<()> {
        if !self.buffer.is_empty() {
            self.target.write(&mut self.buffer)?;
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

    fn write(&mut self, buffer: &mut GameColumns) -> anyhow::Result<()> {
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
        if writer.in_progress_rows() == 0 && writer.bytes_written() >= MAX_FILE_SIZE {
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
        create_dir_all_durable(parent)?;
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
    use shakmaty::{CastlingMode, Move, Position as _};
    use tempfile::TempDir;

    use super::*;
    use crate::{
        input::Eval,
        output::Issue,
        testing::{Pgn, fixtures},
    };

    struct NotInPgn {
        id: &'static str,
        last_move: &'static str,
        berserk: [bool; 2],
        draw_offers: Option<&'static [u16]>,
        initial_eval: Option<Eval>,
        final_move_time: Option<i32>,
        issues: &'static [Issue],
    }

    const NOT_IN_PGN: &[NotInPgn] = &[
        NotInPgn {
            id: "1wKQzy0d",
            last_move: "2017-04-15T00:15:23Z",
            berserk: [false, false],
            draw_offers: None,
            initial_eval: None,
            final_move_time: None,
            issues: &[],
        },
        NotInPgn {
            id: "61GB107o",
            last_move: "2026-10-15T00:08:09Z",
            berserk: [false, false],
            draw_offers: Some(&[103]),
            initial_eval: None,
            final_move_time: Some(3),
            issues: &[],
        },
        NotInPgn {
            id: "6JFrdaxt",
            last_move: "2026-10-15T06:25:31Z",
            berserk: [false, false],
            draw_offers: Some(&[114, 121]),
            initial_eval: None,
            final_move_time: None,
            issues: &[],
        },
        NotInPgn {
            id: "IJrMTgML",
            last_move: "2017-04-15T00:04:26Z",
            berserk: [false, true],
            draw_offers: None,
            initial_eval: None,
            final_move_time: None,
            issues: &[],
        },
        NotInPgn {
            id: "iHTBc3OM",
            last_move: "2026-10-15T00:06:08Z",
            berserk: [false, false],
            draw_offers: Some(&[]),
            initial_eval: Some(Eval {
                cp: Some(19),
                mate: None,
            }),
            final_move_time: Some(1),
            issues: &[],
        },
        NotInPgn {
            id: "miHiLX7i",
            last_move: "2017-05-15T00:25:02Z",
            berserk: [false, false],
            draw_offers: None,
            initial_eval: None,
            final_move_time: None,
            issues: &[],
        },
        NotInPgn {
            id: "oWNtVTrS",
            last_move: "2017-04-15T00:14:29Z",
            berserk: [false, false],
            draw_offers: None,
            initial_eval: None,
            final_move_time: Some(1),
            issues: &[],
        },
        NotInPgn {
            id: "q3wZQEBT",
            last_move: "2026-10-31T18:53:29Z",
            berserk: [false, false],
            draw_offers: Some(&[]),
            initial_eval: Some(Eval {
                cp: Some(19),
                mate: None,
            }),
            final_move_time: None,
            issues: &[],
        },
    ];

    fn pgn_variant(variant: LilaVariant) -> &'static str {
        match variant {
            LilaVariant::Standard => "Standard",
            LilaVariant::Chess960 => "Chess960",
            LilaVariant::Crazyhouse => "Crazyhouse",
            LilaVariant::Antichess => "Antichess",
            LilaVariant::RacingKings => "Racing Kings",
            other => panic!("no fixture for {other:?}"),
        }
    }

    fn rfc3339(date_time: DateTime) -> String {
        date_time.try_to_rfc3339_string().unwrap()
    }

    #[test]
    fn test_convert_like_pgn_exports() {
        let fixtures = fixtures();
        assert_eq!(
            fixtures
                .iter()
                .map(|(id, _, _)| id.as_str())
                .collect::<Vec<_>>(),
            NOT_IN_PGN.iter().map(|game| game.id).collect::<Vec<_>>(),
            "every fixture needs its NOT_IN_PGN entry, in order"
        );
        for ((_, raw, pgn), expected) in fixtures.into_iter().zip(NOT_IN_PGN) {
            check_like_pgn_export(raw, &pgn, expected);
        }
    }

    fn check_like_pgn_export(raw: RawGame, pgn: &Pgn, expected: &NotInPgn) {
        let id = expected.id;
        let month = Month::from_date_time(raw.last_move()).unwrap();
        let mut players = Players::load(Path::new(""), PlayersFingerprint::default()).unwrap();
        let game = convert(raw, month, &mut players).unwrap().unwrap();

        assert!(
            pgn.tag("Site").unwrap().ends_with(&format!("/{id}")),
            "{id}"
        );
        assert_eq!(game.id.as_str(), id);
        assert_eq!(
            pgn_variant(game.variant),
            pgn.tag("Variant").unwrap_or("Standard"),
            "{id} variant"
        );
        assert_eq!(
            game.result.to_string(),
            pgn.tag("Result").unwrap(),
            "{id} result"
        );
        assert_eq!(
            game.termination.as_str(),
            pgn.tag("Termination").unwrap(),
            "{id} termination"
        );
        assert_eq!(
            rfc3339(game.start),
            format!(
                "{}T{}Z",
                pgn.tag("UTCDate").unwrap().replace('.', "-"),
                pgn.tag("UTCTime").unwrap()
            ),
            "{id} start"
        );
        for (color, name) in [(Color::White, "White"), (Color::Black, "Black")] {
            assert_eq!(
                game.rating
                    .get(color)
                    .map(|rating| rating.to_string())
                    .as_deref(),
                pgn.tag(&format!("{name}Elo")),
                "{id} {name} rating"
            );
            assert_eq!(
                game.rating_diff
                    .get(color)
                    .map(|diff| format!("{diff:+}"))
                    .as_deref(),
                pgn.tag(&format!("{name}RatingDiff")),
                "{id} {name} rating diff"
            );
        }
        assert_eq!(
            game.clock.map_or("-".to_owned(), |clock| format!(
                "{}+{}",
                clock.limit_seconds, clock.increment_seconds
            )),
            pgn.tag("TimeControl").unwrap(),
            "{id} clock"
        );
        let event = pgn.tag("Event").unwrap();
        assert_eq!(
            game.arena_id.as_deref(),
            event.split_once("/tournament/").map(|(_, arena)| arena),
            "{id} arena"
        );
        assert_eq!(
            game.swiss_id.as_deref(),
            event.split_once("/swiss/").map(|(_, swiss)| swiss),
            "{id} swiss"
        );

        let initial = match pgn.tag("FEN") {
            Some(fen) => VariantPosition::from_setup(
                game.variant.into(),
                fen.parse::<Fen>().unwrap().into_setup(),
                CastlingMode::Chess960,
            )
            .unwrap(),
            None => VariantPosition::new(game.variant.into()),
        };
        assert_eq!(
            game.fen
                .clone()
                .unwrap_or_else(|| Fen::default().to_string()),
            Fen::from_position(&initial, EnPassantMode::Legal).to_string(),
            "{id} fen"
        );
        assert_eq!(usize::from(game.plies), pgn.sans.len(), "{id} plies");
        let mut pos = initial.clone();
        let moves: Vec<Move> = pgn
            .sans
            .iter()
            .map(|san| {
                let m = san.to_move(&pos).unwrap();
                pos.play_unchecked(m);
                m
            })
            .collect();
        assert!(
            replay::replay(initial.clone(), &moves, game.plies, game.result).moves == game.moves,
            "{id} moves"
        );

        match &game.move_times {
            None => assert!(pgn.clocks.iter().all(Option::is_none), "{id} move times"),
            Some(move_times) => {
                let clock = game.clock.unwrap();
                let mut previous = game
                    .berserk
                    .map(|berserk| clock.initial(berserk).round_seconds());
                let mut turn = initial.turn();
                for (ply, &pgn_clock) in pgn.clocks.iter().enumerate() {
                    let pgn_clock = pgn_clock.unwrap();
                    let ends_game =
                        ply + 1 == pgn.clocks.len() && expected.final_move_time.is_none();
                    let increment = if ends_game || *game.berserk.get(turn) {
                        0
                    } else {
                        i32::from(clock.increment_seconds)
                    };
                    assert_eq!(
                        move_times[ply],
                        Some(previous.get(turn) - pgn_clock + increment),
                        "{id} move time of ply {}",
                        ply + 1
                    );
                    *previous.get_mut(turn) = pgn_clock;
                    turn = !turn;
                }
                assert_eq!(move_times.len(), pgn.clocks.len() + 1, "{id} move times");
                assert_eq!(
                    move_times.last().copied().flatten(),
                    expected.final_move_time,
                    "{id} final move time"
                );
            }
        }

        match (&game.eval_cp, &game.eval_mate) {
            (None, None) => assert!(pgn.evals.iter().all(Option::is_none), "{id} evals"),
            (Some(cp), Some(mate)) => {
                let evals: Vec<Option<Eval>> = cp
                    .iter()
                    .zip(mate)
                    .map(|(&cp, &mate)| {
                        (cp.is_some() || mate.is_some()).then_some(Eval { cp, mate })
                    })
                    .collect();
                assert_eq!(evals[0], expected.initial_eval, "{id} initial eval");
                assert_eq!(evals[1..], pgn.evals, "{id} evals");
            }
            _ => panic!("{id}: eval_cp and eval_mate not both set"),
        }

        assert_eq!(
            rfc3339(game.last_move),
            expected.last_move,
            "{id} last move"
        );
        assert_eq!(
            [game.berserk.white, game.berserk.black],
            expected.berserk,
            "{id} berserk"
        );
        assert_eq!(
            game.draw_offers
                .as_ref()
                .map(|plies| plies.iter().map(|ply| ply.0).collect::<Vec<_>>()),
            expected.draw_offers.map(<[u16]>::to_vec),
            "{id} draw offers"
        );
        assert_eq!(game.issues, expected.issues, "{id} issues");
    }

    #[test]
    fn test_create_dir_all_durable() {
        let dir = TempDir::new().unwrap();
        let nested = dir.path().join("games").join("standard").join("blitz");
        create_dir_all_durable(&nested).unwrap();
        assert!(nested.is_dir());
        create_dir_all_durable(&nested).unwrap();

        File::create(dir.path().join("file")).unwrap();
        assert!(create_dir_all_durable(&dir.path().join("file").join("dir")).is_err());
    }

    #[test]
    fn test_remove_stale_partitions() {
        let dir = TempDir::new().unwrap();
        let out = dir.path();
        let month: Month = "2026-11".parse().unwrap();
        let partition = |variant: LilaVariant, speed: Speed, month: Month| PartitionKey {
            month,
            variant,
            speed,
        };
        let written = partition(LilaVariant::Standard, Speed::Blitz, month);
        let stale = partition(LilaVariant::Standard, Speed::Bullet, month);
        let stale_variant = partition(LilaVariant::Atomic, Speed::Blitz, month);
        let other_month = partition(LilaVariant::Standard, Speed::Bullet, month.prev().unwrap());
        for key in [written, stale, stale_variant, other_month] {
            fs::create_dir_all(key.dir(out)).unwrap();
            File::create(key.dir(out).join("part-0000.parquet")).unwrap();
        }
        fs::create_dir_all(out.join("games").join("standard")).unwrap();
        File::create(out.join("games").join("stray")).unwrap();

        remove_stale_partitions(out, month, &HashSet::from([written.dir(Path::new(""))])).unwrap();

        assert!(written.dir(out).exists());
        assert!(!stale.dir(out).exists());
        assert!(stale.dir(out).parent().unwrap().exists());
        assert!(!stale_variant.dir(out).exists());
        assert!(other_month.dir(out).exists());

        remove_stale_partitions(&out.join("missing"), month, &HashSet::new()).unwrap();
    }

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
    fn test_move_times() {
        let clock = Clock {
            limit_seconds: 180,
            increment_seconds: 2,
        };
        let history = |white: &[i32], black: &[i32]| ByColor {
            white: white.iter().copied().map(Centis).collect(),
            black: black.iter().copied().map(Centis).collect(),
        };
        let no_berserk = ByColor {
            white: false,
            black: false,
        };
        let white_berserk = ByColor {
            white: true,
            black: false,
        };
        let move_times = |history, berserk, start_ply, plies| {
            super::move_times(clock, &history, berserk, Ply(start_ply), plies)
        };
        assert_eq!(
            move_times(history(&[18000, 17000], &[18000, 17800]), no_berserk, 0, 3),
            Some(vec![Some(2), Some(2), Some(12), Some(2)])
        );
        assert_eq!(
            move_times(history(&[18000, 17000], &[18000]), no_berserk, 0, 3),
            Some(vec![Some(2), Some(2), Some(10), None])
        );
        assert_eq!(
            move_times(history(&[18000, 0], &[18000, 17000]), no_berserk, 1, 3),
            Some(vec![Some(2), Some(2), Some(12), Some(180)])
        );
        assert_eq!(
            move_times(history(&[9000, 8000], &[18000, 17800]), white_berserk, 0, 3),
            Some(vec![Some(0), Some(2), Some(10), Some(2)])
        );
        assert_eq!(
            move_times(history(&[18000], &[18000]), no_berserk, 0, 3),
            None
        );
        assert_eq!(
            move_times(history(&[18000], &[]), no_berserk, 0, 0),
            Some(vec![Some(0)])
        );
    }
}
