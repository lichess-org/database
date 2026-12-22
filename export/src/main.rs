use std::path::PathBuf;

use anyhow::Context as _;
use clap::Parser;
use mongodb::bson::DateTime;

mod games;
mod input;
mod issues;
mod month;
mod output;
mod players;
mod replay;

use crate::{
    games::{Games, first_missing, load_state},
    input::Db,
    month::Month,
    players::Players,
};

const GRACE_MILLIS: i64 = 22 * 24 * 60 * 60 * 1000;

const BATCH_SIZE: usize = 1000;

#[derive(Parser)]
struct Args {
    #[clap(long, default_value = "mongodb://localhost/lichess")]
    db: String,
    #[clap(long)]
    out: PathBuf,
    #[clap(long, value_name = "YYYY-MM")]
    until: Option<Month>,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();

    // Until --until, at most today minus grace period
    let latest = Month::from_date_time(DateTime::from_millis(
        DateTime::now().timestamp_millis() - GRACE_MILLIS,
    ))
    .and_then(Month::prev)
    .context("no month to export")?;
    let until = args.until.map_or(latest, |until| until.min(latest));

    // Find the first missing month in the output directory
    let Some(first_missing) = first_missing(&args.out, until).context("failed to scan --out")?
    else {
        println!("up to date until {until}");
        return Ok(());
    };
    println!("exporting from {first_missing} until {until}");
    let state = load_state(&args.out, first_missing).context("failed to load state")?;
    let mut players = Players::load(&args.out, state.players).context("failed to load players")?;

    // Database connection
    let db = Db::connect(&args.db)?;

    // Load users
    let users = db.users()?;

    let scan_from = first_missing.start();
    let scan_until = until.next().context("month overflow")?.start();
    println!(
        "fetching {} unfinished games, scanning games created from {scan_from} until {scan_until}",
        state.unfinished.len()
    );

    // Scan games
    let mut games = Games::new(args.out.clone(), first_missing, until);
    for ids in state.unfinished.chunks(BATCH_SIZE) {
        games.push_batch(db.games_by_ids(ids)?, &mut players, &users)?;
    }
    let mut scanned = 0;
    for batch in db.rated_games(scan_from, scan_until, BATCH_SIZE)? {
        let batch = batch?;
        scanned += batch.len();
        games.push_batch(batch, &mut players, &users)?;
    }
    games.finish(scan_until, &mut players, &users)?;
    println!("scanned {scanned} games");

    Ok(())
}
