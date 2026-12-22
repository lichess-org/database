use anyhow::Context as _;
use mongodb::{
    bson::{DateTime, Document, doc},
    sync::{Client, Cursor, Database},
};

use crate::input::{GameId, RawAnalysis, RawGame, RawUser, Users};

pub struct Db {
    db: Database,
}

impl Db {
    pub fn connect(uri: &str) -> anyhow::Result<Db> {
        let client = Client::with_uri_str(uri).context("invalid --db")?;
        Ok(Db {
            db: client
                .default_database()
                .unwrap_or_else(|| client.database("lichess")),
        })
    }

    pub fn users(&self) -> anyhow::Result<Users> {
        let mut users = Users::new();
        for row in self
            .db
            .collection::<RawUser>("user4")
            .find(Document::new())
            .projection(RawUser::projection())
            .run()?
        {
            if let Some((id, info)) = row?.into_id_and_info() {
                users.insert(id, info);
            }
        }
        Ok(users)
    }

    pub fn rated_games(
        &self,
        from: DateTime,
        until: DateTime,
        batch_size: usize,
    ) -> anyhow::Result<GameBatches> {
        let cursor = self
            .db
            .collection::<RawGame>("game5")
            .find(doc! { "ca": { "$gte": from, "$lt": until }, "ra": true })
            .projection(RawGame::projection())
            .sort(doc! { "ca": 1 })
            .batch_size(u32::try_from(batch_size)?)
            .run()?;
        Ok(GameBatches { cursor, batch_size })
    }

    pub fn games_by_ids(&self, ids: &[GameId]) -> anyhow::Result<Vec<RawGame>> {
        let batch_size = u32::try_from(ids.len())?.max(1);
        let ids: Vec<&str> = ids.iter().map(GameId::as_str).collect();
        self.db
            .collection::<RawGame>("game5")
            .find(doc! { "_id": { "$in": ids } })
            .projection(RawGame::projection())
            .batch_size(batch_size)
            .run()?
            .map(|game| game.map_err(Into::into))
            .collect()
    }

    pub fn analyses(&self, ids: &[GameId]) -> anyhow::Result<Vec<RawAnalysis>> {
        let batch_size = u32::try_from(ids.len())?.max(1);
        let ids: Vec<&str> = ids.iter().map(GameId::as_str).collect();
        self.db
            .collection::<RawAnalysis>("analysis2")
            .find(doc! { "_id": { "$in": ids } })
            .projection(RawAnalysis::projection())
            .batch_size(batch_size)
            .run()?
            .map(|analysis| analysis.map_err(Into::into))
            .collect()
    }
}

pub struct GameBatches {
    cursor: Cursor<RawGame>,
    batch_size: usize,
}

impl Iterator for GameBatches {
    type Item = anyhow::Result<Vec<RawGame>>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut batch = Vec::with_capacity(self.batch_size);
        for game in self.cursor.by_ref().take(self.batch_size) {
            match game {
                Ok(game) => batch.push(game),
                Err(err) => return Some(Err(err.into())),
            }
        }
        (!batch.is_empty()).then_some(Ok(batch))
    }
}
