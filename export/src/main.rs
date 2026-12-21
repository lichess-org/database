use std::fs::File;

use anyhow::Context as _;
use clap::Parser;
use mongodb::{
    bson::{Document, doc},
    sync::Client,
};

mod parquet;
mod player;
mod user;

use ::parquet::arrow::ArrowWriter;
use user::User;

use crate::{parquet::PlayerColumns, player::Players, user::UserId};

#[derive(Parser)]
struct Args {
    #[clap(long, default_value = "mongodb://localhost/lichess")]
    db: String,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();

    let db = Client::with_uri_str(args.db).context("invalid --db")?;

    let mut players: Players = db
        .default_database()
        .unwrap_or_else(|| db.database("lichess"))
        .collection::<User>("user4")
        .find(Document::new())
        .projection(doc! {"username": 1, "title": 1})
        .run()?
        .collect::<Result<Players, _>>()?;

    println!("{:?}", players.id(&UserId::from("revoof")));

    let mut player_columns: PlayerColumns = players.iter().collect();

    let player_file = File::create("player.parquet")?;
    let mut writer = ArrowWriter::try_new(
        player_file,
        PlayerColumns::schema(),
        Some(PlayerColumns::writer_properties()),
    )?;
    writer.write(&player_columns.record_batch())?;
    writer.close()?;

    Ok(())
}
