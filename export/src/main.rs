use std::{collections::HashMap, fs::File};

use anyhow::Context as _;
use clap::Parser;
use mongodb::{
    bson::{Document, doc},
    sync::Client,
};

mod input;
mod output;
mod player;

use parquet::arrow::ArrowWriter;

use crate::{input::User, input::UserId, output::PlayerColumns, player::Players};

#[derive(Parser)]
struct Args {
    #[clap(long, default_value = "mongodb://localhost/lichess")]
    db: String,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();

    let db = Client::with_uri_str(args.db).context("invalid --db")?;

    let mut players = Players::new();
    players.assign_id(&UserId::from("revoof"));

    let mut users = HashMap::new();
    for row in db
        .default_database()
        .unwrap_or_else(|| db.database("lichess"))
        .collection::<User>("user4")
        .find(Document::new())
        .projection(doc! {"username": 1, "title": 1})
        .run()?
    {
        if let Some((id, info)) = row?.into_id_and_info() {
            users.insert(id, info);
        }
    }

    let mut player_columns: PlayerColumns = players.export(|user_id| users.get(user_id)).collect();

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
