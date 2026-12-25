use std::{fmt, str::FromStr};

use anyhow::{Context as _, ensure};
use serde::{Deserialize, Serialize};

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct GameId([u8; 8]);

impl GameId {
    pub fn as_str(&self) -> &str {
        str::from_utf8(&self.0).expect("game id is ascii")
    }
}

impl Serialize for GameId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for GameId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct GameIdVisitor;

        impl serde::de::Visitor<'_> for GameIdVisitor {
            type Value = GameId;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("game id")
            }

            fn visit_str<E: serde::de::Error>(self, s: &str) -> Result<GameId, E> {
                GameId::from_str(s).map_err(E::custom)
            }
        }

        deserializer.deserialize_str(GameIdVisitor)
    }
}

impl FromStr for GameId {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> anyhow::Result<Self> {
        ensure!(s.is_ascii(), "game id must be ascii");
        Ok(GameId(s.as_bytes().try_into().context("invalid game id")?))
    }
}

impl fmt::Display for GameId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
