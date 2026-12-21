use anyhow::Context as _;
use clap::Parser;
use mongodb::{bson::Document, sync::Client};

mod user;

use user::User;

#[derive(Parser)]
struct Args {
    #[clap(long, default_value = "mongodb://localhost/lichess")]
    db: String,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();

    let db = Client::with_uri_str(args.db).context("invalid --db")?;

    let user_collection = db
        .default_database()
        .unwrap_or_else(|| db.database("lichess"))
        .collection::<User>("user4");

    let cursor = user_collection.find(Document::new()).run()?;
    for row in cursor {
        println!("{:?}", row);
    }

    Ok(())
}
