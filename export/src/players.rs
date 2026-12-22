use std::{
    collections::HashMap,
    fs::{self, File},
    io,
    path::Path,
};

use anyhow::{Context as _, ensure};
use arrow::{array::AsArray as _, datatypes::UInt32Type};
use parquet::arrow::{ArrowWriter, ProjectionMask, arrow_reader::ParquetRecordBatchReaderBuilder};

use crate::{
    input::{UserId, UserInfo},
    output::{BorrowedPlayer, PlayerColumns, PlayerId},
};

pub struct Players {
    ids: HashMap<UserId, PlayerId>,
    players: Vec<UserId>, // indexed by PlayerId
    users: HashMap<UserId, UserInfo>,
}

impl Players {
    pub fn load(out: &Path, users: HashMap<UserId, UserInfo>) -> anyhow::Result<Players> {
        let mut players = Players {
            ids: HashMap::new(),
            players: Vec::new(),
            users,
        };

        let file = match File::open(out.join("players.parquet")) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(players),
            Err(err) => return Err(err.into()),
        };
        let builder = ParquetRecordBatchReaderBuilder::try_new(file)?;
        let mask = ProjectionMask::columns(builder.parquet_schema(), ["id", "name"]);
        for batch in builder.with_projection(mask).build()? {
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
        Ok(players)
    }

    pub fn assign_id(&mut self, user_id: &UserId) -> PlayerId {
        if let Some(player_id) = self.ids.get(user_id).copied() {
            player_id
        } else {
            let player_id = PlayerId(self.players.len() as u32);
            self.ids.insert(user_id.clone(), player_id);
            self.players.push(user_id.clone());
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
