use std::{
    fs::{self, File},
    path::Path,
};

use anyhow::{Context as _, ensure};
use arrow::{array::AsArray as _, datatypes::UInt32Type};
use indexmap::IndexSet;
use parquet::arrow::{ArrowWriter, ProjectionMask, arrow_reader::ParquetRecordBatchReaderBuilder};
use serde::{Deserialize, Serialize};
use xxhash_rust::xxh3::Xxh3;

use crate::{
    input::{UserId, UserInfo, Users},
    output::{BorrowedPlayer, PgnPlayer, PlayerColumns, PlayerId},
};

pub struct Players {
    players: IndexSet<UserId>, // indexed by PlayerId
    checksum: Xxh3,
    users: Users,
}

fn player_id(index: usize) -> PlayerId {
    PlayerId(u32::try_from(index).expect("32 bit player id"))
}

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayersFingerprint {
    len: u32,
    checksum: u64,
}

impl Players {
    fn new() -> Players {
        Players {
            players: IndexSet::new(),
            checksum: Xxh3::new(),
            users: Users::new(),
        }
    }

    pub fn load(out: &Path, fingerprint: PlayersFingerprint) -> anyhow::Result<Players> {
        let mut players = Players::new();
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
        player_id(self.players.len()).into()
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
        self.users.retain(|_, info| info.bot);
        for info in self.users.values_mut() {
            *info = UserInfo {
                bot: true,
                ..UserInfo::default()
            };
        }
        for user in users {
            let (user_id, info) = user?;
            if info != UserInfo::default() || self.is_bot(&user_id) {
                self.users.insert(user_id, info);
            }
        }
        Ok(())
    }

    pub fn is_bot(&self, user_id: &UserId) -> bool {
        self.users.get(user_id).is_some_and(|info| info.bot)
    }

    pub fn pgn_player<'a>(&'a self, user_id: Option<&'a UserId>) -> PgnPlayer<'a> {
        let Some(user_id) = user_id else {
            return PgnPlayer {
                name: "?",
                title: None,
            };
        };
        let info = self.users.get(user_id);
        PgnPlayer {
            name: info
                .and_then(|info| info.name.as_deref())
                .unwrap_or(user_id.as_str()),
            title: info.and_then(|info| {
                if info.bot {
                    Some("BOT")
                } else {
                    info.title.as_deref()
                }
            }),
        }
    }

    pub fn assign_id(&mut self, user_id: &UserId) -> PlayerId {
        if let Some(index) = self.players.get_index_of(user_id) {
            return player_id(index);
        }
        self.checksum.update(user_id.as_str().as_bytes());
        self.checksum.update(&[0]);
        player_id(self.players.insert_full(user_id.clone()).0)
    }

    fn export(&self) -> impl Iterator<Item = BorrowedPlayer<'_>> {
        self.players
            .iter()
            .enumerate()
            .map(move |(index, user_id)| {
                let user_info = self.users.get(user_id);
                BorrowedPlayer {
                    id: player_id(index),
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
    use tempfile::TempDir;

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
            users: Users::from([
                (UserId::from("deletedbot"), info(None, None, true)),
                (
                    UserId::from("deletedgm"),
                    info(Some("DeletedGM"), Some("GM"), false),
                ),
                (UserId::from("downgraded"), info(None, None, true)),
                (UserId::from("renamed"), info(Some("ReNamed"), None, false)),
            ]),
            ..Players::new()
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

    fn players(user_ids: &[&str]) -> Players {
        let mut players = Players::new();
        for &user_id in user_ids {
            players.assign_id(&UserId::from(user_id));
        }
        players
    }

    fn exported(players: &Players) -> Vec<(u32, String, Option<String>, bool)> {
        players
            .export()
            .map(|p| (p.id.0, p.name.to_owned(), p.title.map(Into::into), p.bot))
            .collect()
    }

    fn load_error(out: &Path, fingerprint: PlayersFingerprint) -> String {
        match Players::load(out, fingerprint) {
            Ok(_) => panic!("expected load to fail"),
            Err(err) => format!("{err:#}"),
        }
    }

    #[test]
    fn test_commit_and_load() {
        let dir = TempDir::new().unwrap();
        let mut players = players(&["maia1", "plain", "drnykterstein", "deletedbot"]);
        players
            .merge_users([
                Ok((
                    UserId::from("drnykterstein"),
                    info(Some("DrNykterstein"), Some("GM"), false),
                )),
                Ok((UserId::from("maia1"), info(Some("maia1"), None, true))),
                Ok((UserId::from("deletedbot"), info(None, None, true))),
            ])
            .unwrap();
        players.commit(dir.path()).unwrap();

        let mut loaded = Players::load(dir.path(), players.fingerprint()).unwrap();
        assert_eq!(loaded.fingerprint(), players.fingerprint());
        assert_eq!(
            exported(&loaded),
            [
                (0, "maia1".to_owned(), None, true),
                (1, "plain".to_owned(), None, false),
                (2, "DrNykterstein".to_owned(), Some("GM".to_owned()), false),
                (3, "deletedbot".to_owned(), None, true),
            ]
        );
        assert_eq!(exported(&loaded), exported(&players));

        assert_eq!(
            loaded.assign_id(&UserId::from("drnykterstein")),
            PlayerId(2)
        );
        assert_eq!(loaded.assign_id(&UserId::from("new")), PlayerId(4));
    }

    #[test]
    fn test_load_nothing() {
        let dir = TempDir::new().unwrap();
        let loaded = Players::load(dir.path(), PlayersFingerprint::default()).unwrap();
        assert_eq!(loaded.fingerprint(), Players::new().fingerprint());
    }

    #[test]
    fn test_load_after_crash() {
        let dir = TempDir::new().unwrap();
        let mut players = players(&["alice", "bob"]);
        let fingerprint = players.fingerprint();
        players.assign_id(&UserId::from("carol"));
        players.commit(dir.path()).unwrap();

        let mut loaded = Players::load(dir.path(), fingerprint).unwrap();
        assert_eq!(loaded.fingerprint(), fingerprint);
        assert_eq!(loaded.assign_id(&UserId::from("dave")), PlayerId(2));
    }

    #[test]
    fn test_load_mismatch() {
        let dir = TempDir::new().unwrap();
        players(&["alice", "bob"]).commit(dir.path()).unwrap();

        for other in [&["alice", "eve"], &["bob", "alice"]] {
            assert!(
                load_error(dir.path(), players(other).fingerprint()).contains("checksum mismatch")
            );
        }
        assert!(
            load_error(
                dir.path(),
                players(&["alice", "bob", "carol"]).fingerprint()
            )
            .contains("expected 3 players, found only 2")
        );
    }

    #[test]
    fn test_load_inconsistent_ids() {
        let dir = TempDir::new().unwrap();
        let write = |rows: &[(u32, &str)]| {
            let mut columns: PlayerColumns = rows
                .iter()
                .map(|&(id, name)| BorrowedPlayer {
                    id: PlayerId(id),
                    name,
                    title: None,
                    bot: false,
                })
                .collect();
            let mut writer = ArrowWriter::try_new(
                File::create(dir.path().join("players.parquet")).unwrap(),
                PlayerColumns::schema(),
                None,
            )
            .unwrap();
            writer.write(&columns.take_record_batch()).unwrap();
            writer.close().unwrap();
        };
        let fingerprint = PlayersFingerprint {
            len: 2,
            checksum: 0,
        };

        write(&[(0, "Alice"), (1, "alice")]);
        assert!(load_error(dir.path(), fingerprint).contains("inconsistent player id 1 for alice"));

        write(&[(1, "alice"), (0, "bob")]);
        assert!(load_error(dir.path(), fingerprint).contains("inconsistent player id 1 for alice"));
    }
}
