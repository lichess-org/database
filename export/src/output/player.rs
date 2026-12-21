use std::sync::Arc;

use arrow::{
    array::{BooleanBuilder, RecordBatch, StringBuilder, UInt32Builder},
    datatypes::{DataType, Field, Schema, SchemaRef},
};
use parquet::{
    basic::{Compression, Encoding, ZstdLevel},
    file::{
        metadata::SortingColumn,
        properties::{EnabledStatistics, WriterProperties},
    },
    schema::types::ColumnPath,
};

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
    pub fn new() -> PlayerColumns {
        PlayerColumns {
            id: UInt32Builder::new(),
            name: StringBuilder::new(),
            title: StringBuilder::new(),
            bot: BooleanBuilder::new(),
        }
    }

    pub fn with_capacity(capacity: usize) -> PlayerColumns {
        PlayerColumns {
            id: UInt32Builder::with_capacity(capacity),
            name: StringBuilder::with_capacity(capacity, capacity * 11),
            title: StringBuilder::with_capacity(capacity, 0),
            bot: BooleanBuilder::with_capacity(capacity),
        }
    }

    pub fn push(&mut self, player: BorrowedPlayer<'_>) {
        self.id.append_value(player.id.into());
        self.name.append_value(player.name);
        self.title.append_option(player.title);
        self.bot.append_value(player.bot);
    }

    pub fn schema() -> SchemaRef {
        Arc::new(Schema::new(vec![
            Field::new("id", DataType::UInt32, false),
            Field::new("name", DataType::Utf8, false),
            Field::new("title", DataType::Utf8, true),
            Field::new("bot", DataType::Boolean, false),
        ]))
    }

    pub fn writer_properties() -> WriterProperties {
        WriterProperties::builder()
            .set_compression(Compression::ZSTD(ZstdLevel::try_new(3).unwrap()))
            .set_statistics_enabled(EnabledStatistics::Page)
            .set_dictionary_enabled(false)
            .set_column_encoding(ColumnPath::from("id"), Encoding::DELTA_BINARY_PACKED)
            .set_column_encoding(ColumnPath::from("name"), Encoding::DELTA_LENGTH_BYTE_ARRAY)
            .set_column_dictionary_enabled(ColumnPath::from("title"), true)
            .set_sorting_columns(Some(vec![SortingColumn {
                column_idx: 0,
                descending: false,
                nulls_first: false,
            }]))
            .build()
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
            columns.push(player);
        }
        columns
    }
}
