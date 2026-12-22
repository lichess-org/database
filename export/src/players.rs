use std::{
    collections::HashMap,
    fs::{self, File},
    path::Path,
};

use anyhow::{Context as _, ensure};
use arrow::{array::AsArray as _, datatypes::UInt32Type};
use parquet::arrow::{ArrowWriter, ProjectionMask, arrow_reader::ParquetRecordBatchReaderBuilder};
use serde::{Deserialize, Serialize};
use xxhash_rust::xxh3::Xxh3;

use crate::{
    input::{UserId, UserInfo, Users},
    output::{BorrowedPlayer, PlayerColumns, PlayerId},
};

pub struct Players {
    ids: HashMap<UserId, PlayerId>,
    players: Vec<UserId>, // indexed by PlayerId
    checksum: Xxh3,
    users: Users,
}

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayersFingerprint {
    len: u32,
    checksum: u64,
}

impl Players {
    pub fn load(out: &Path, fingerprint: PlayersFingerprint) -> anyhow::Result<Players> {
        let mut players = Players {
            ids: HashMap::new(),
            players: Vec::new(),
            checksum: Xxh3::new(),
            users: Users::new(),
        };
        if fingerprint.len == 0 {
            return Ok(players);
        }

        let file = File::open(out.join("players.parquet"))?;
        let builder = ParquetRecordBatchReaderBuilder::try_new(file)?;
        let mask =
            ProjectionMask::columns(builder.parquet_schema(), ["id", "name", "title", "bot"]);
        'batches: for batch in builder.with_projection(mask).build()? {
            let batch = batch?;
            let id = batch
                .column_by_name("id")
                .context("missing id column")?
                .as_primitive::<UInt32Type>();
            let name = batch
                .column_by_name("name")
                .context("missing name column")?
                .as_string::<i32>();
            let title = batch
                .column_by_name("title")
                .context("missing title column")?
                .as_string::<i32>();
            let bot = batch
                .column_by_name("bot")
                .context("missing bot column")?
                .as_boolean();
            for (((id, name), title), bot) in id
                .values()
                .iter()
                .zip(name.iter())
                .zip(title.iter())
                .zip(bot.iter())
            {
                if players.len() >= fingerprint.len {
                    break 'batches;
                }
                let id = PlayerId(*id);
                let name = name.context("null name")?;
                let user_id = UserId::from(name);
                ensure!(
                    players.assign_id(&user_id) == id,
                    "inconsistent player id {} for {}",
                    u32::from(id),
                    user_id.as_str()
                );
                let mut info = UserInfo::new(&user_id, Some(name.into()), title.map(Into::into));
                info.bot = bot.context("null bot")?;
                if info != UserInfo::default() {
                    players.users.insert(user_id, info);
                }
            }
        }
        ensure!(
            players.len() == fingerprint.len,
            "expected {} players, found only {}",
            fingerprint.len,
            players.len()
        );
        ensure!(
            players.fingerprint() == fingerprint,
            "players checksum mismatch"
        );
        Ok(players)
    }

    fn len(&self) -> u32 {
        u32::try_from(self.players.len()).expect("32 bit player id")
    }

    pub fn fingerprint(&self) -> PlayersFingerprint {
        PlayersFingerprint {
            len: self.len(),
            checksum: self.checksum.digest(),
        }
    }

    pub fn merge_users(
        &mut self,
        users: impl IntoIterator<Item = anyhow::Result<(UserId, UserInfo)>>,
    ) -> anyhow::Result<()> {
        let mut merged = Users::new();
        for user in users {
            let (user_id, info) = user?;
            if info != UserInfo::default() || self.is_bot(&user_id) {
                merged.insert(user_id, info);
            }
        }
        for (user_id, info) in &self.users {
            if info.bot && !merged.contains_key(user_id) {
                merged.insert(
                    user_id.clone(),
                    UserInfo {
                        bot: true,
                        ..UserInfo::default()
                    },
                );
            }
        }
        self.users = merged;
        Ok(())
    }

    pub fn is_bot(&self, user_id: &UserId) -> bool {
        self.users.get(user_id).is_some_and(|info| info.bot)
    }

    pub fn assign_id(&mut self, user_id: &UserId) -> PlayerId {
        if let Some(player_id) = self.ids.get(user_id).copied() {
            player_id
        } else {
            let player_id = PlayerId(self.len());
            self.ids.insert(user_id.clone(), player_id);
            self.players.push(user_id.clone());
            self.checksum.update(user_id.as_str().as_bytes());
            self.checksum.update(&[0]);
            player_id
        }
    }

    fn export(&self) -> impl Iterator<Item = BorrowedPlayer<'_>> {
        self.players
            .iter()
            .enumerate()
            .map(move |(index, user_id)| {
                let player_id = PlayerId(u32::try_from(index).expect("32 bit player id"));
                let user_info = self.users.get(user_id);
                BorrowedPlayer {
                    id: player_id,
                    name: user_info
                        .and_then(|u| u.name.as_deref())
                        .unwrap_or(user_id.as_str()),
                    title: user_info.and_then(|u| u.title.as_deref()),
                    bot: user_info.is_some_and(|u| u.bot),
                }
            })
    }

    pub fn commit(&self, out: &Path) -> anyhow::Result<()> {
        let staging = out.join(".staging");
        fs::create_dir_all(&staging)?;
        let staged = staging.join("players.parquet");

        let mut columns: PlayerColumns = self.export().collect();
        let mut writer = ArrowWriter::try_new(
            File::create(&staged)?,
            PlayerColumns::schema(),
            Some(PlayerColumns::writer_properties()),
        )?;
        writer.write(&columns.take_record_batch())?;
        writer.into_inner()?.sync_all()?;

        fs::rename(&staged, out.join("players.parquet"))?;
        File::open(out)?.sync_all()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(name: Option<&str>, title: Option<&str>, bot: bool) -> UserInfo {
        UserInfo {
            name: name.map(Into::into),
            title: title.map(Into::into),
            bot,
        }
    }

    #[test]
    fn test_merge_users() {
        let mut players = Players {
            ids: HashMap::new(),
            players: Vec::new(),
            checksum: Xxh3::new(),
            users: Users::from([
                (UserId::from("deletedbot"), info(None, None, true)),
                (
                    UserId::from("deletedgm"),
                    info(Some("DeletedGM"), Some("GM"), false),
                ),
                (UserId::from("downgraded"), info(None, None, true)),
                (UserId::from("renamed"), info(Some("ReNamed"), None, false)),
            ]),
        };
        players
            .merge_users([
                Ok((UserId::from("downgraded"), UserInfo::default())),
                Ok((UserId::from("plain"), UserInfo::default())),
                Ok((
                    UserId::from("renamed"),
                    info(Some("RENAMED"), Some("FM"), false),
                )),
            ])
            .unwrap();
        assert!(players.is_bot(&UserId::from("deletedbot")));
        assert!(!players.users.contains_key(&UserId::from("deletedgm")));
        assert!(!players.is_bot(&UserId::from("downgraded")));
        assert!(!players.users.contains_key(&UserId::from("plain")));
        assert_eq!(
            players.users[&UserId::from("renamed")],
            info(Some("RENAMED"), Some("FM"), false)
        );
    }
}
