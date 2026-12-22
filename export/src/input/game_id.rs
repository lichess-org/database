use std::{fmt, str::FromStr};

use anyhow::{Context as _, ensure};
use serde::Deserialize;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Ord, PartialOrd)]
pub struct GameId([u8; 8]);

impl GameId {
    pub fn as_str(&self) -> &str {
        str::from_utf8(&self.0).expect("game id is ascii")
    }
}

impl<'de> Deserialize<'de> for GameId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let s = <&str>::deserialize(deserializer)?;
        GameId::from_str(s).map_err(serde::de::Error::custom)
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
