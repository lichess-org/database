use std::sync::Arc;

use arrow::{
    array::{BooleanBuilder, RecordBatch, StringBuilder, UInt32Builder},
    datatypes::{DataType, SchemaRef},
};
use parquet::{
    basic::Encoding,
    file::{metadata::SortingColumn, properties::WriterProperties},
};

use crate::output::columns::{self, Column};

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub struct PlayerId(pub u32);

impl From<u32> for PlayerId {
    fn from(value: u32) -> Self {
        PlayerId(value)
    }
}

impl From<PlayerId> for u32 {
    fn from(player_id: PlayerId) -> Self {
        player_id.0
    }
}

pub struct BorrowedPlayer<'a> {
    pub id: PlayerId,
    pub name: &'a str,
    pub title: Option<&'a str>,
    pub bot: bool,
}

pub struct PlayerColumns {
    id: UInt32Builder,
    name: StringBuilder,
    title: StringBuilder,
    bot: BooleanBuilder,
}

impl PlayerColumns {
    pub fn with_capacity(capacity: usize) -> PlayerColumns {
        PlayerColumns {
            id: UInt32Builder::with_capacity(capacity),
            name: StringBuilder::with_capacity(capacity, capacity * 11),
            title: StringBuilder::with_capacity(capacity, 0),
            bot: BooleanBuilder::with_capacity(capacity),
        }
    }

    pub fn push(&mut self, player: &BorrowedPlayer<'_>) {
        self.id.append_value(player.id.into());
        self.name.append_value(player.name);
        self.title.append_option(player.title);
        self.bot.append_value(player.bot);
    }

    fn columns() -> [Column; 4] {
        [
            Column::new("id", DataType::UInt32, false).encoding(Encoding::DELTA_BINARY_PACKED),
            Column::new("name", DataType::Utf8, false).encoding(Encoding::DELTA_LENGTH_BYTE_ARRAY),
            Column::new("title", DataType::Utf8, true).dictionary(),
            Column::new("bot", DataType::Boolean, false),
        ]
    }

    pub fn schema() -> SchemaRef {
        columns::schema(&Self::columns())
    }

    pub fn writer_properties() -> WriterProperties {
        columns::writer_properties(
            &Self::columns(),
            WriterProperties::builder().set_sorting_columns(Some(vec![SortingColumn {
                column_idx: 0,
                descending: false,
                nulls_first: false,
            }])),
        )
    }

    pub fn take_record_batch(&mut self) -> RecordBatch {
        RecordBatch::try_new(
            Self::schema(),
            vec![
                Arc::new(self.id.finish()),
                Arc::new(self.name.finish()),
                Arc::new(self.title.finish()),
                Arc::new(self.bot.finish()),
            ],
        )
        .expect("record batch")
    }
}

impl<'a> FromIterator<BorrowedPlayer<'a>> for PlayerColumns {
    fn from_iter<T: IntoIterator<Item = BorrowedPlayer<'a>>>(iter: T) -> Self {
        let iter = iter.into_iter();
        let (capacity, _) = iter.size_hint();
        let mut columns = PlayerColumns::with_capacity(capacity);
        for player in iter {
            columns.push(&player);
        }
        columns
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::columns::tests::{assert_leaf_paths, roundtrip};

    #[test]
    fn test_leaf_paths() {
        assert_leaf_paths(&PlayerColumns::columns());
    }

    #[test]
    fn test_roundtrip() {
        let mut columns: PlayerColumns = [
            BorrowedPlayer {
                id: PlayerId(0),
                name: "DrNykterstein",
                title: Some("GM"),
                bot: false,
            },
            BorrowedPlayer {
                id: PlayerId(1),
                name: "maia1",
                title: None,
                bot: true,
            },
        ]
        .into_iter()
        .collect();
        let rows = roundtrip(
            &columns.take_record_batch(),
            PlayerColumns::writer_properties(),
        );
        let row = |values: [&str; 4]| -> Vec<(String, String)> {
            ["id", "name", "title", "bot"]
                .into_iter()
                .zip(values)
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect()
        };
        assert_eq!(
            rows,
            [
                row(["0", "DrNykterstein", "GM", "false"]),
                row(["1", "maia1", "", "true"])
            ]
        );
    }
}
