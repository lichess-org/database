use std::{collections::HashMap, fs::File, io, path::PathBuf};

use anyhow::{Context as _, ensure};
use arrow::{array::AsArray as _, datatypes::UInt32Type};
use clap::Parser;
use mongodb::{
    bson::{DateTime, Document, doc},
    sync::Client,
};

// TODO: mod games;
mod input;
mod month;
mod output;
mod partition;
mod players;

use parquet::arrow::{ArrowWriter, ProjectionMask, arrow_reader::ParquetRecordBatchReaderBuilder};

use crate::{
    input::{RawGame, RawUser, UserId},
    month::Month,
    output::{PlayerColumns, PlayerId},
    partition::PartitionKey,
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

impl Args {
    fn load_players(&self) -> anyhow::Result<Players> {
        let mut players = Players::new();

        match File::open(self.out.join("players.parquet")) {
            Ok(file) => {
                let builder = ParquetRecordBatchReaderBuilder::try_new(file)?;
                let mask = ProjectionMask::columns(builder.parquet_schema(), ["id", "name"]);
                let reader = builder.with_projection(mask).build()?;
                for batch in reader {
                    let batch = batch?;
                    let id = batch
                        .column_by_name("id")
                        .context("missing id column")?
                        .as_primitive::<UInt32Type>();
                    let name = batch
                        .column_by_name("name")
                        .context("missing name column")?
                        .as_string::<i32>();
                    for (id, name) in id.values().iter().zip(name.iter()) {
                        let id = PlayerId(*id);
                        let user_id = UserId::from(name.context("null name")?);
                        ensure!(
                            players.assign_id(&user_id) == id,
                            "inconsistent player id {} for {}",
                            u32::from(id),
                            user_id.as_str()
                        );
                    }
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }

        Ok(players)
    }

    fn db_client(&self) -> anyhow::Result<Client> {
        Client::with_uri_str(&self.db).context("invalid --db")
    }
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
    let Some(first_missing) =
        PartitionKey::first_missing(&args.out, until).context("failed to scan --out")?
    else {
        println!("up to date until {until}");
        return Ok(());
    };
    println!("exporting from {first_missing} until {until}");

    // TODO: Players
    let players = args.load_players().context("failed to load --players")?;

    // Database connection
    let db = args.db_client()?;

    // Load users
    let mut users = HashMap::new();
    for row in db
        .default_database()
        .unwrap_or_else(|| db.database("lichess"))
        .collection::<RawUser>("user4")
        .find(Document::new())
        .projection(doc! {"username": 1, "title": 1})
        .run()?
    {
        if let Some((id, info)) = row?.into_id_and_info() {
            users.insert(id, info);
        }
    }

    let scan_from =
        DateTime::from_millis(first_missing.month.start().timestamp_millis() - GRACE_MILLIS);
    let scan_until = until.next().context("month overflow")?.start();
    println!("scanning games created from {scan_from} until {scan_until}");

    // Scan games
    let mut batch = Vec::with_capacity(BATCH_SIZE);
    let mut scanned = 0;
    for game in db
        .default_database()
        .unwrap_or_else(|| db.database("lichess"))
        .collection::<RawGame>("game5")
        .find(doc! { "ca": { "$gte": scan_from, "$lt": scan_until } })
        .sort(doc! { "ca": 1 })
        .batch_size(BATCH_SIZE as u32)
        .run()?
    {
        batch.push(game?);
        if batch.len() >= BATCH_SIZE {
            process_batch(&batch);
            scanned += batch.len();
            batch.clear();
        }
    }
    process_batch(&batch);
    scanned += batch.len();
    println!("scanned {scanned} games");

    // Commit players
    let mut player_columns: PlayerColumns = players.export(|user_id| users.get(user_id)).collect();
    let player_file = File::create("player.parquet")?;
    let mut writer = ArrowWriter::try_new(
        player_file,
        PlayerColumns::schema(),
        Some(PlayerColumns::writer_properties()),
    )?;
    writer.write(&player_columns.take_record_batch())?;
    writer.close()?;

    Ok(())
}

fn process_batch(_batch: &[RawGame]) {}
