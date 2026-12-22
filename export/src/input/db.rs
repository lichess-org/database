use anyhow::Context as _;
use mongodb::{
    bson::{self, DateTime, Document, RawDocumentBuf, doc},
    sync::{Client, Cursor, Database},
};
use serde::de::DeserializeOwned;

use crate::input::{GameId, RawAnalysis, RawGame, RawUser, UserId, UserInfo};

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
}

pub trait Source {
    fn users(&self) -> anyhow::Result<impl Iterator<Item = anyhow::Result<(UserId, UserInfo)>>>;

    fn rated_games(
        &self,
        from: DateTime,
        until: DateTime,
        batch_size: usize,
    ) -> anyhow::Result<impl Iterator<Item = anyhow::Result<Vec<RawGame>>>>;

    fn games_by_ids(&self, ids: &[GameId]) -> anyhow::Result<Vec<RawGame>>;

    fn analyses(&self, ids: &[GameId]) -> anyhow::Result<Vec<RawAnalysis>>;
}

impl Source for Db {
    fn users(&self) -> anyhow::Result<impl Iterator<Item = anyhow::Result<(UserId, UserInfo)>>> {
        Ok(self
            .db
            .collection::<RawDocumentBuf>("user4")
            .find(Document::new())
            .projection(RawUser::projection())
            .run()?
            .filter_map(|row| {
                deserialize::<RawUser>("user4", row)
                    .map(RawUser::into_id_and_info)
                    .transpose()
            }))
    }

    fn rated_games(
        &self,
        from: DateTime,
        until: DateTime,
        batch_size: usize,
    ) -> anyhow::Result<impl Iterator<Item = anyhow::Result<Vec<RawGame>>>> {
        let cursor = self
            .db
            .collection::<RawDocumentBuf>("game5")
            .find(doc! { "ca": { "$gte": from, "$lt": until }, "ra": true })
            .projection(RawGame::projection())
            .sort(doc! { "ca": 1 })
            .batch_size(u32::try_from(batch_size)?)
            .run()?;
        Ok(GameBatches { cursor, batch_size })
    }

    fn games_by_ids(&self, ids: &[GameId]) -> anyhow::Result<Vec<RawGame>> {
        let batch_size = u32::try_from(ids.len())?.max(1);
        let ids: Vec<&str> = ids.iter().map(GameId::as_str).collect();
        self.db
            .collection::<RawDocumentBuf>("game5")
            .find(doc! { "_id": { "$in": ids } })
            .projection(RawGame::projection())
            .batch_size(batch_size)
            .run()?
            .map(|game| deserialize("game5", game))
            .collect()
    }

    fn analyses(&self, ids: &[GameId]) -> anyhow::Result<Vec<RawAnalysis>> {
        let batch_size = u32::try_from(ids.len())?.max(1);
        let ids: Vec<&str> = ids.iter().map(GameId::as_str).collect();
        self.db
            .collection::<RawDocumentBuf>("analysis2")
            .find(doc! { "_id": { "$in": ids } })
            .projection(RawAnalysis::projection())
            .batch_size(batch_size)
            .run()?
            .map(|analysis| deserialize("analysis2", analysis))
            .collect()
    }
}

fn deserialize<T: DeserializeOwned>(
    collection: &str,
    document: mongodb::error::Result<RawDocumentBuf>,
) -> anyhow::Result<T> {
    let document = document.with_context(|| format!("failed to read from {collection}"))?;
    bson::deserialize_from_slice(document.as_bytes()).with_context(|| {
        let id = match document.get("_id") {
            Ok(Some(id)) => format!("{id:?}"),
            _ => "without _id".to_owned(),
        };
        format!("failed to deserialize {collection} document {id}")
    })
}

struct GameBatches {
    cursor: Cursor<RawDocumentBuf>,
    batch_size: usize,
}

impl Iterator for GameBatches {
    type Item = anyhow::Result<Vec<RawGame>>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut batch = Vec::with_capacity(self.batch_size);
        for game in self.cursor.by_ref().take(self.batch_size) {
            match deserialize("game5", game) {
                Ok(game) => batch.push(game),
                Err(err) => return Some(Err(err)),
            }
        }
        (!batch.is_empty()).then_some(Ok(batch))
    }
}

#[cfg(test)]
mod tests {
    use mongodb::bson::rawdoc;

    use super::*;

    #[test]
    fn test_deserialize_error_names_document() {
        let document = rawdoc! { "_id": "abcdefgh", "s": "not a status" };
        let err = deserialize::<RawGame>("game5", Ok(document)).unwrap_err();
        assert!(format!("{err:#}").contains("game5 document String(\"abcdefgh\")"));
    }
}
