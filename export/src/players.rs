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
    input::{UserId, Users},
    output::{BorrowedPlayer, PlayerColumns, PlayerId},
};

pub struct Players {
    ids: HashMap<UserId, PlayerId>,
    players: Vec<UserId>, // indexed by PlayerId
    checksum: Xxh3,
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
        };
        if fingerprint.len == 0 {
            return Ok(players);
        }

        let file = File::open(out.join("players.parquet"))?;
        let builder = ParquetRecordBatchReaderBuilder::try_new(file)?;
        let mask = ProjectionMask::columns(builder.parquet_schema(), ["id", "name"]);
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
            for (id, name) in id.values().iter().zip(name.iter()) {
                if players.len() >= fingerprint.len {
                    break 'batches;
                }
                let id = PlayerId(*id);
                let user_id = UserId::from(name.context("null name")?);
                ensure!(
                    players.assign_id(&user_id) == id,
                    "inconsistent player id {} for {}",
                    u32::from(id),
                    user_id.as_str()
                );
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

    pub fn assign_id(&mut self, user_id: &UserId) -> PlayerId {
        if let Some(player_id) = self.ids.get(user_id).copied() {
            player_id
        } else {
            let player_id = PlayerId(self.players.len() as u32);
            self.ids.insert(user_id.clone(), player_id);
            self.players.push(user_id.clone());
            self.checksum.update(user_id.as_str().as_bytes());
            self.checksum.update(&[0]);
            player_id
        }
    }

    fn export<'a>(&'a self, users: &'a Users) -> impl Iterator<Item = BorrowedPlayer<'a>> {
        self.players
            .iter()
            .enumerate()
            .map(move |(index, user_id)| {
                let player_id = PlayerId(u32::try_from(index).expect("32 bit player id"));
                let user_info = users.get(user_id);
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

    pub fn commit(&self, out: &Path, users: &Users) -> anyhow::Result<()> {
        let staging = out.join(".staging");
        fs::create_dir_all(&staging)?;
        let staged = staging.join("players.parquet");

        let mut columns: PlayerColumns = self.export(users).collect();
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
