use serde::Deserialize;

use crate::input::GameId;

#[derive(Debug, Deserialize)]
pub struct RawGame {
    #[serde(rename = "_id")]
    pub id: GameId,
}
