use std::{
    collections::HashMap,
    iter,
    num::NonZero,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use anyhow::Context as _;
use clap::Parser;
use mongodb::bson::DateTime;
use tikv_jemallocator::Jemalloc;

mod games;
mod input;
mod issues;
mod month;
mod output;
mod pgns;
mod players;
mod readme;
mod replay;
#[cfg(test)]
mod testing;

use crate::{
    games::{Games, first_missing, load_state, write_readme},
    input::{Db, GameId, RawGame, Source},
    month::Month,
    output::Openings,
    pgns::Pgns,
    players::Players,
};

#[global_allocator]
static GLOBAL: Jemalloc = Jemalloc;

const BATCH_SIZE: usize = 10_000;

const MAX_DEFAULT_THREADS: usize = 10;

const PROGRESS_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Parser)]
struct Args {
    #[clap(long, default_value = "mongodb://localhost/lichess")]
    db: String,
    #[clap(long)]
    out: PathBuf,
    /// Also write <variant>/lichess_db_<variant>_rated_<month>.pgn.zst for each
    /// exported month, unless the file already exists, and update
    /// <variant>/counts.txt
    #[clap(long, value_name = "DIRECTORY")]
    pgns: Option<PathBuf>,
    /// File from https://github.com/lichess-org/chess-openings, to include
    /// opening tags in PGNs. Can be given multiple times
    #[clap(long, value_name = "TSV", requires = "pgns")]
    openings: Vec<PathBuf>,
    /// Number of threads for formatting and for compressing PGNs [default:
    /// number of available CPUs minus 1, at most 10]
    #[clap(long, value_name = "N", requires = "pgns")]
    threads: Option<NonZero<usize>>,
    #[clap(long, value_name = "YYYY-MM")]
    until: Option<Month>,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();

    // Until --until, at most today minus grace period
    let now = DateTime::now();
    let latest = iter::successors(Month::from_date_time(now), |month| month.prev())
        .find(|month| month.cutoff().is_some_and(|cutoff| cutoff <= now))
        .context("no month to export")?;
    let until = args.until.map_or(latest, |until| until.min(latest));

    // PGN output
    let openings = (!args.openings.is_empty())
        .then(|| Openings::read(&args.openings))
        .transpose()?;
    let threads = args.threads.unwrap_or_else(default_threads);
    let pgns = args.pgns.map(|dir| Pgns::new(dir, openings, threads));

    // Database connection
    let db = Db::connect(&args.db)?;

    export(&db, &args.out, pgns, until)
}

fn default_threads() -> NonZero<usize> {
    let available = thread::available_parallelism().map_or(1, NonZero::get);
    NonZero::new((available - 1).min(MAX_DEFAULT_THREADS)).unwrap_or(NonZero::<usize>::MIN)
}

fn export(
    source: &impl Source,
    out: &Path,
    mut pgns: Option<Pgns>,
    until: Month,
) -> anyhow::Result<()> {
    // Find the first missing month in the output directory
    let first_missing = first_missing(out).context("failed to scan --out")?;
    let state = load_state(out, first_missing).context("failed to load state")?;
    if first_missing > until {
        // The template may have changed since the last export
        let last_month = first_missing.prev().context("month underflow")?;
        write_readme(out, state.stats, last_month)?;
        println!("up to date until {last_month}");
        return Ok(());
    }
    println!("exporting from {first_missing} until {until}");
    let mut players = Players::load(out, state.players).context("failed to load players")?;

    // Load users
    players.merge_users(source.users()?)?;

    // Scan games
    let scan_from = first_missing.start();
    let scan_until = until.next().context("month overflow")?.start();
    println!(
        "fetching {} unfinished games, scanning games created from {scan_from} until {scan_until}",
        state.unfinished.len()
    );
    let mut games = Games::new(out.to_owned(), first_missing, until, state.stats);
    for ids in state.unfinished.chunks(BATCH_SIZE) {
        games.push_batch(
            with_analyses(source, source.games_by_ids(ids)?)?,
            &mut players,
        )?;
    }
    let mut progress = Progress::new();
    for batch in source.rated_games(scan_from, scan_until, BATCH_SIZE)? {
        let batch = with_analyses(source, batch?)?;
        progress.update(&batch);
        // PGNs first, because they are not retried once the month is committed
        if let Some(pgns) = &mut pgns {
            pgns.push_batch(&batch, &players)?;
        }
        games.push_batch(batch, &mut players)?;
    }
    if let Some(pgns) = &mut pgns {
        pgns.finish()?;
    }
    games.finish(scan_until, &mut players)?;
    println!("scanned {} games", progress.scanned);

    Ok(())
}

fn with_analyses(source: &impl Source, mut batch: Vec<RawGame>) -> anyhow::Result<Vec<RawGame>> {
    let ids: Vec<GameId> = batch
        .iter()
        .filter(|game| game.analysed)
        .map(|game| game.id)
        .collect();
    if ids.is_empty() {
        return Ok(batch);
    }
    let mut analyses = source
        .analyses(&ids)?
        .into_iter()
        .map(|raw| {
            Ok((
                raw.id,
                raw.parse()
                    .with_context(|| format!("analysis of {}", raw.id))?,
            ))
        })
        .collect::<anyhow::Result<HashMap<_, _>>>()?;
    for game in &mut batch {
        game.analysis = analyses.remove(&game.id);
    }
    Ok(batch)
}

struct Progress {
    scanned: usize,
    last_scanned: usize,
    last_report: Instant,
}

impl Progress {
    fn new() -> Progress {
        Progress {
            scanned: 0,
            last_scanned: 0,
            last_report: Instant::now(),
        }
    }

    fn update(&mut self, batch: &[RawGame]) {
        self.scanned += batch.len();
        let elapsed = self.last_report.elapsed();
        if elapsed < PROGRESS_INTERVAL {
            return;
        }
        if let Some(game) = batch.last() {
            println!(
                "reached {}, scanned {} games, {:.0} games/s",
                game.start.to_jiff().strftime("%Y-%m-%d %H:%M"),
                self.scanned,
                (self.scanned - self.last_scanned) as f64 / elapsed.as_secs_f64()
            );
        }
        self.last_scanned = self.scanned;
        self.last_report = Instant::now();
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, fs};

    use arrow::{
        array::{Array, AsArray as _},
        datatypes::UInt32Type,
    };
    use bytes::Bytes;
    use mongodb::bson::{self, Binary, Document, doc, spec::BinarySubtype};
    use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
    use tempfile::TempDir;

    use super::*;
    use crate::{
        input::{RawAnalysis, UserId, UserInfo},
        testing::files,
    };

    #[derive(Clone)]
    struct Lila {
        games: Vec<Document>,
        users: Vec<(UserId, UserInfo)>,
    }

    impl Lila {
        fn update(&mut self, id: &str, fields: Document) {
            self.games
                .iter_mut()
                .find(|game| game.get_str("_id").ok() == Some(id))
                .expect("game to update")
                .extend(fields);
        }
    }

    impl Source for Lila {
        fn users(
            &self,
        ) -> anyhow::Result<impl Iterator<Item = anyhow::Result<(UserId, UserInfo)>>> {
            Ok(self.users.clone().into_iter().map(Ok))
        }

        fn rated_games(
            &self,
            from: DateTime,
            until: DateTime,
            batch_size: usize,
        ) -> anyhow::Result<impl Iterator<Item = anyhow::Result<Vec<RawGame>>>> {
            let mut games: Vec<&Document> = self
                .games
                .iter()
                .filter(|game| {
                    game.get_bool("ra").ok() == Some(true)
                        && (from..until).contains(game.get_datetime("ca").unwrap())
                })
                .collect();
            games.sort_by_key(|game| *game.get_datetime("ca").unwrap());
            let batches: Vec<_> = games
                .chunks(batch_size)
                .map(|batch| batch.iter().map(|&game| raw_game(game)).collect())
                .collect();
            Ok(batches.into_iter())
        }

        fn games_by_ids(&self, ids: &[GameId]) -> anyhow::Result<Vec<RawGame>> {
            self.games
                .iter()
                .filter(|game| {
                    ids.iter()
                        .any(|id| game.get_str("_id").ok() == Some(id.as_str()))
                })
                .map(raw_game)
                .collect()
        }

        fn analyses(&self, _ids: &[GameId]) -> anyhow::Result<Vec<RawAnalysis>> {
            Ok(Vec::new())
        }
    }

    fn raw_game(game: &Document) -> anyhow::Result<RawGame> {
        Ok(bson::deserialize_from_document(game.clone())?)
    }

    const STARTED: i32 = 20;
    const ABORTED: i32 = 25;
    const RESIGN: i32 = 31;

    fn date(date_time: &str) -> DateTime {
        DateTime::parse_rfc3339_str(date_time).unwrap()
    }

    fn game(id: &str, [white, black]: [&str; 2], created: &str, last_move: &str) -> Document {
        doc! {
            "_id": id,
            "us": [white, black],
            "ca": date(created),
            "ua": date(last_move),
            "s": RESIGN,
            "w": true,
            "t": 0,
            "c": Binary { subtype: BinarySubtype::Generic, bytes: vec![3, 2, 0, 0, 0, 0, 0, 0] },
            "ra": true,
        }
    }

    fn correspondence(mut game: Document) -> Document {
        game.remove("c");
        game
    }

    fn with(mut game: Document, fields: Document) -> Document {
        game.extend(fields);
        game
    }

    fn month(month: &str) -> Month {
        month.parse().unwrap()
    }

    fn partitions(out: &Path) -> BTreeMap<String, Vec<String>> {
        let mut partitions = BTreeMap::<String, Vec<String>>::new();
        for (path, bytes) in files(&out.join("games")) {
            let ids = partitions
                .entry(path.parent().unwrap().display().to_string())
                .or_default();
            for batch in ParquetRecordBatchReaderBuilder::try_new(Bytes::from(bytes))
                .unwrap()
                .build()
                .unwrap()
            {
                let batch = batch.unwrap();
                let column = batch.column_by_name("id").unwrap().as_string::<i32>();
                ids.extend(column.iter().map(|id| id.unwrap().to_owned()));
            }
        }
        partitions
    }

    fn players(out: &Path) -> Vec<(String, Option<String>, bool)> {
        let bytes = Bytes::from(fs::read(out.join("players.parquet")).unwrap());
        let mut players = Vec::new();
        for batch in ParquetRecordBatchReaderBuilder::try_new(bytes)
            .unwrap()
            .build()
            .unwrap()
        {
            let batch = batch.unwrap();
            let id = batch
                .column_by_name("id")
                .unwrap()
                .as_primitive::<UInt32Type>();
            let name = batch.column_by_name("name").unwrap().as_string::<i32>();
            let title = batch.column_by_name("title").unwrap().as_string::<i32>();
            let bot = batch.column_by_name("bot").unwrap().as_boolean();
            for row in 0..batch.num_rows() {
                assert_eq!(id.value(row) as usize, players.len());
                players.push((
                    name.value(row).to_owned(),
                    title.is_valid(row).then(|| title.value(row).to_owned()),
                    bot.value(row),
                ));
            }
        }
        players
    }

    fn player_names(out: &Path) -> Vec<String> {
        players(out).into_iter().map(|(name, _, _)| name).collect()
    }

    fn unfinished(out: &Path, month: Month) -> Vec<String> {
        let mut ids: Vec<String> = load_state(out, month)
            .unwrap()
            .unfinished
            .iter()
            .map(|id| id.as_str().to_owned())
            .collect();
        ids.sort();
        ids
    }

    fn without_states(files: BTreeMap<PathBuf, Vec<u8>>) -> BTreeMap<PathBuf, Vec<u8>> {
        files
            .into_iter()
            .filter(|(path, _)| !path.starts_with(".state"))
            .collect()
    }

    fn lila() -> (Lila, Lila) {
        let t1 = Lila {
            games: vec![
                game(
                    "jan00001",
                    ["alice", "bob"],
                    "2013-01-10T12:00:00Z",
                    "2013-01-10T12:05:00Z",
                ),
                game(
                    "jan00002",
                    ["bob", "drnykterstein"],
                    "2013-01-10T11:00:00Z",
                    "2013-01-10T12:05:00Z",
                ),
                game(
                    "jan00003",
                    ["carol", "alice"],
                    "2013-01-10T12:01:00Z",
                    "2013-01-10T12:02:00Z",
                ),
                with(
                    correspondence(game(
                        "jan00004",
                        ["dave", "alice"],
                        "2013-01-05T00:00:00Z",
                        "2013-01-20T00:00:00Z",
                    )),
                    doc! { "v": 2 },
                ),
                with(
                    game(
                        "jan00005",
                        ["frank", "grace"],
                        "2013-01-15T00:00:00Z",
                        "2013-01-16T00:00:00Z",
                    ),
                    doc! { "s": STARTED, "w": null },
                ),
                game(
                    "jan00006",
                    ["alice", "dave"],
                    "2013-01-31T23:50:00Z",
                    "2013-02-01T00:10:00Z",
                ),
                with(
                    correspondence(game(
                        "jan00007",
                        ["erin", "bob"],
                        "2013-01-25T00:00:00Z",
                        "2013-01-26T00:00:00Z",
                    )),
                    doc! { "s": STARTED, "w": null },
                ),
                with(
                    game(
                        "jan00008",
                        ["zed1", "zed2"],
                        "2013-01-11T00:00:00Z",
                        "2013-01-11T00:01:00Z",
                    ),
                    doc! { "s": ABORTED, "w": null },
                ),
                with(
                    game(
                        "jan00009",
                        ["zed3", "alice"],
                        "2013-01-11T00:00:00Z",
                        "2013-01-11T00:01:00Z",
                    ),
                    doc! { "v": 3, "if": "4k3/8/8/8/8/8/4P3/4K3 w - - 0 1" },
                ),
                game(
                    "jan00010",
                    ["", "zed4"],
                    "2013-01-11T00:00:00Z",
                    "2013-01-11T00:01:00Z",
                ),
                with(
                    game(
                        "jan00011",
                        ["zed5", "alice"],
                        "2013-01-11T00:00:00Z",
                        "2013-01-11T00:01:00Z",
                    ),
                    doc! { "ra": false },
                ),
            ],
            users: vec![
                (
                    UserId::from("drnykterstein"),
                    UserInfo::new(
                        &UserId::from("drnykterstein"),
                        Some("DrNykterstein".into()),
                        Some("GM".into()),
                    ),
                ),
                (
                    UserId::from("botty"),
                    UserInfo::new(&UserId::from("botty"), None, Some("BOT".into())),
                ),
            ],
        };

        let mut t2 = t1.clone();
        t2.update(
            "jan00007",
            doc! { "s": RESIGN, "w": false, "ua": date("2013-02-10T00:00:00Z") },
        );
        t2.games.extend([
            game(
                "feb00001",
                ["botty", "carol"],
                "2013-02-03T00:00:00Z",
                "2013-02-03T00:05:00Z",
            ),
            game(
                "feb00002",
                ["heidi", "alice"],
                "2013-02-28T23:59:00Z",
                "2013-03-01T00:01:00Z",
            ),
        ]);

        (t1, t2)
    }

    #[test]
    fn test_export() {
        let (_, t2) = lila();
        let dir = TempDir::new().unwrap();
        let out = dir.path();
        export(&t2, out, None, month("2013-02")).unwrap();

        assert_eq!(
            partitions(out),
            BTreeMap::from(
                [
                    (
                        "chess960/correspondence/year=2013/month=01",
                        vec!["jan00004"]
                    ),
                    (
                        "standard/blitz/year=2013/month=01",
                        vec!["jan00003", "jan00001", "jan00002"]
                    ),
                    (
                        "standard/blitz/year=2013/month=02",
                        vec!["jan00006", "feb00001"]
                    ),
                    (
                        "standard/correspondence/year=2013/month=02",
                        vec!["jan00007"]
                    ),
                ]
                .map(|(dir, ids)| (dir.to_owned(), ids.into_iter().map(Into::into).collect()))
            )
        );

        assert_eq!(
            players(out),
            [
                ("carol".to_owned(), None, false),
                ("alice".to_owned(), None, false),
                ("bob".to_owned(), None, false),
                ("DrNykterstein".to_owned(), Some("GM".to_owned()), false),
                ("dave".to_owned(), None, false),
                ("botty".to_owned(), None, true),
                ("erin".to_owned(), None, false),
            ]
        );

        assert_eq!(
            unfinished(out, month("2013-02")),
            ["jan00005", "jan00006", "jan00007"]
        );
        assert_eq!(unfinished(out, month("2013-03")), ["feb00002", "jan00005"]);
        assert!(!out.join(".state").join("2013-04.postcard").exists());

        let readme = fs::read_to_string(out.join("README.md")).unwrap();
        assert!(readme.contains("**7** games up to and including **2013-02**"));
        assert!(readme.contains("**85.7%** of games are `standard`"));
    }

    #[test]
    fn test_export_monthly_like_at_once() {
        let (t1, t2) = lila();

        let at_once = TempDir::new().unwrap();
        export(&t2, at_once.path(), None, month("2013-02")).unwrap();

        let monthly = TempDir::new().unwrap();
        export(&t1, monthly.path(), None, month("2013-01")).unwrap();
        assert_eq!(
            unfinished(monthly.path(), month("2013-02")),
            ["jan00005", "jan00006", "jan00007"]
        );
        export(&t2, monthly.path(), None, month("2013-02")).unwrap();

        assert_eq!(
            without_states(files(monthly.path())),
            without_states(files(at_once.path()))
        );
        for month in [month("2013-02"), month("2013-03")] {
            assert_eq!(
                load_state(monthly.path(), month).unwrap().players,
                load_state(at_once.path(), month).unwrap().players
            );
            assert_eq!(
                unfinished(monthly.path(), month),
                unfinished(at_once.path(), month)
            );
        }
    }

    #[test]
    fn test_export_again() {
        let (_, t2) = lila();
        let dir = TempDir::new().unwrap();
        let out = dir.path();
        export(&t2, out, None, month("2013-02")).unwrap();
        let exported = files(out);

        export(&t2, out, None, month("2013-02")).unwrap();
        assert_eq!(files(out), exported);

        // README is refreshed, and describes the entire export despite --until
        fs::write(out.join("README.md"), b"outdated").unwrap();
        export(&t2, out, None, month("2013-01")).unwrap();
        assert_eq!(files(out), exported);

        fs::remove_file(out.join(".state").join("2013-03.postcard")).unwrap();
        let stale = out.join("games/atomic/blitz/year=2013/month=02");
        fs::create_dir_all(&stale).unwrap();
        fs::write(stale.join("part-0000.parquet"), b"stale").unwrap();
        export(&t2, out, None, month("2013-02")).unwrap();
        assert_eq!(files(out), exported);
    }

    #[test]
    fn test_export_drops_game_of_complete_month() {
        let (_, mut lila) = lila();
        let dir = TempDir::new().unwrap();
        let out = dir.path();
        export(&lila, out, None, month("2013-02")).unwrap();

        lila.update("jan00005", doc! { "s": RESIGN, "w": true });
        export(&lila, out, None, month("2013-03")).unwrap();

        assert_eq!(
            partitions(out).get("standard/blitz/year=2013/month=03"),
            Some(&vec!["feb00002".to_owned()])
        );
        assert_eq!(
            player_names(out),
            [
                "carol",
                "alice",
                "bob",
                "DrNykterstein",
                "dave",
                "botty",
                "erin",
                "heidi"
            ]
        );
        assert!(unfinished(out, month("2013-04")).is_empty());
    }

    fn pgn_ids(pgns: &Path) -> BTreeMap<String, Vec<String>> {
        files(pgns)
            .into_iter()
            .filter(|(path, _)| !path.ends_with("counts.txt"))
            .map(|(path, bytes)| {
                let pgn = String::from_utf8(zstd::decode_all(&bytes[..]).unwrap()).unwrap();
                let ids = pgn
                    .lines()
                    .filter_map(|line| line.strip_prefix("[Site \"https://lichess.org/game/"))
                    .map(|id| id.trim_end_matches("\"]").to_owned())
                    .collect();
                (path.display().to_string(), ids)
            })
            .collect()
    }

    #[test]
    fn test_export_pgns() {
        let (t1, t2) = lila();
        let dir = TempDir::new().unwrap();
        let out = dir.path().join("out");
        let pgns = dir.path().join("pgns");
        let expected = |files: &[(&str, &[&str])]| -> BTreeMap<String, Vec<String>> {
            files
                .iter()
                .map(|&(path, ids)| {
                    (
                        path.to_owned(),
                        ids.iter().copied().map(Into::into).collect(),
                    )
                })
                .collect()
        };
        let jan_chess960 = "chess960/lichess_db_chess960_rated_2013-01.pgn.zst";
        let jan_standard = "standard/lichess_db_standard_rated_2013-01.pgn.zst";
        let feb_standard = "standard/lichess_db_standard_rated_2013-02.pgn.zst";
        let jan_standard_ids: &[&str] = &[
            "jan00002", "jan00001", "jan00003", "jan00008", "jan00010", "jan00005", "jan00007",
            "jan00006",
        ];
        let feb_standard_ids: &[&str] = &["feb00001", "feb00002"];

        // By start of game, including aborted and unfinished games
        export(
            &t1,
            &out,
            Some(Pgns::new(pgns.clone(), None, NonZero::new(2).unwrap())),
            month("2013-01"),
        )
        .unwrap();
        let mut january = pgn_ids(&pgns);
        assert_eq!(january[jan_standard].len(), jan_standard_ids.len());
        for ids in january.values_mut() {
            ids.sort();
        }
        let mut sorted_ids = jan_standard_ids.to_vec();
        sorted_ids.sort();
        assert_eq!(
            january,
            expected(&[(jan_chess960, &["jan00004"]), (jan_standard, &sorted_ids),])
        );

        // Later months do not touch previous ones
        let mut before = files(&pgns);
        before.remove(Path::new("standard/counts.txt")).unwrap();
        export(
            &t2,
            &out,
            Some(Pgns::new(pgns.clone(), None, NonZero::new(2).unwrap())),
            month("2013-02"),
        )
        .unwrap();
        let after = files(&pgns);
        assert_eq!(after.len(), before.len() + 2);
        assert_eq!(
            String::from_utf8_lossy(&after[Path::new("standard/counts.txt")]),
            "lichess_db_standard_rated_2013-01.pgn.zst 8\n\
             lichess_db_standard_rated_2013-02.pgn.zst 2\n"
        );
        assert!(before.iter().all(|(path, bytes)| after[path] == *bytes));
        assert_eq!(pgn_ids(&pgns)[feb_standard], feb_standard_ids);

        // Only missing files are written when exporting again
        fs::write(pgns.join(jan_standard), b"existing").unwrap();
        fs::remove_file(pgns.join(feb_standard)).unwrap();
        fs::remove_dir_all(&out).unwrap();
        export(
            &t2,
            &out,
            Some(Pgns::new(pgns.clone(), None, NonZero::new(2).unwrap())),
            month("2013-02"),
        )
        .unwrap();
        let mut expected_files = after;
        expected_files.insert(jan_standard.into(), b"existing".to_vec());
        assert_eq!(files(&pgns), expected_files);
    }
}
