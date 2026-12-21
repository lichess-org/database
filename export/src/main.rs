use anyhow::Context as _;
use clap::Parser;
use mongodb::sync::Client;

#[derive(Parser)]
struct Args {
    #[clap(long, default_value = "mongodb://localhost")]
    db: String,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();

    let _db = Client::with_uri_str(args.db).context("invalid --db")?;

    Ok(())
}
