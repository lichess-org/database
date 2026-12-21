use std::{sync::Arc, time::Instant};

use arrow::{
    array::{
        BinaryBuilder, BooleanBuilder, Int16Builder, Int32Builder, ListBuilder, RecordBatch,
        StringBuilder, TimestampMillisecondBuilder, UInt16Builder, UInt32Builder,
    },
    datatypes::{DataType, Field, Schema, SchemaRef, TimeUnit},
};
use parquet::{
    basic::{Compression, Encoding, ZstdLevel},
    file::properties::{EnabledStatistics, WriterProperties},
    schema::types::ColumnPath,
};
use shakmaty::ByColor;

use crate::output::PlayerId;

struct GameId([u8; 8]);

enum Variant {
    Standard,
    Antichess,
    Atomic,
    Chess960,
    Crazyhouse,
    Horde,
    KingOfTheHill,
    RacingKings,
    ThreeCheck,
}

enum Speed {
    UltraBullet,
    Bullet,
    Blitz,
    Rapid,
    Classical,
    Correspondence,
}

enum GameResult {
    White,
    Draw,
    Black,
}

enum Termination {}

enum Issue {}

pub struct BorrowedGame<'a> {
    id: GameId,
    variant: Variant,
    speed: Speed,
    arena_id: Option<&'a str>,
    swiss_id: Option<&'a str>,
    player_id: ByColor<PlayerId>,
    bot: ByColor<bool>,
    rating: ByColor<i16>,
    rating_diff: ByColor<i16>,
    result: GameResult,
    termination: Termination,
    start: Instant,
    last_move: Instant,
    clock_initial: u32,
    clock_increment: u16,
    berserk: ByColor<bool>,
    fen: Option<&'a str>,
    plies: u16,
    draw_offers: &'a [u16],
    issues: &'a [Issue],
    moves: &'a [u8],
    eval_cp: &'a [Option<i32>],
    eval_mate: &'a [Option<i32>],
}

pub struct GameColumns {
    id: StringBuilder,
    variant: StringBuilder,
    speed: StringBuilder,
    arena_id: StringBuilder,
    swiss_id: StringBuilder,
    player_id: ByColor<UInt32Builder>,
    bot: ByColor<BooleanBuilder>,
    rating: ByColor<Int16Builder>,
    rating_diff: ByColor<Int16Builder>,
    result: StringBuilder,
    termination: StringBuilder,
    start: TimestampMillisecondBuilder,
    last_move: TimestampMillisecondBuilder,
    clock_initial: UInt32Builder,
    clock_increment: UInt16Builder,
    berserk: ByColor<BooleanBuilder>,
    fen: StringBuilder,
    plies: UInt16Builder,
    draw_offers: ListBuilder<UInt16Builder>,
    issues: ListBuilder<StringBuilder>,
    moves: BinaryBuilder,
    eval_cp: ListBuilder<Int32Builder>,
    eval_mate: ListBuilder<Int32Builder>,
    clocks: ListBuilder<Int32Builder>,
}

impl GameColumns {
    pub fn new() -> GameColumns {
        GameColumns {
            id: StringBuilder::new(),
            variant: StringBuilder::new(),
            speed: StringBuilder::new(),
            arena_id: StringBuilder::new(),
            swiss_id: StringBuilder::new(),
            player_id: ByColor::new_with(|_| UInt32Builder::new()),
            bot: ByColor::new_with(|_| BooleanBuilder::new()),
            rating: ByColor::new_with(|_| Int16Builder::new()),
            rating_diff: ByColor::new_with(|_| Int16Builder::new()),
            result: StringBuilder::new(),
            termination: StringBuilder::new(),
            start: TimestampMillisecondBuilder::new(),
            last_move: TimestampMillisecondBuilder::new(),
            clock_initial: UInt32Builder::new(),
            clock_increment: UInt16Builder::new(),
            berserk: ByColor::new_with(|_| BooleanBuilder::new()),
            fen: StringBuilder::new(),
            plies: UInt16Builder::new(),
            draw_offers: ListBuilder::new(UInt16Builder::new()),
            issues: ListBuilder::new(StringBuilder::new()),
            moves: BinaryBuilder::new(),
            eval_cp: ListBuilder::new(Int32Builder::new()),
            eval_mate: ListBuilder::new(Int32Builder::new()),
            clocks: ListBuilder::new(Int32Builder::new()),
        }
    }

    pub fn schema() -> SchemaRef {
        Arc::new(Schema::new(vec![
            Field::new("id", DataType::Utf8, false),
            Field::new("variant", DataType::Utf8, false),
            Field::new("speed", DataType::Utf8, false),
            Field::new("arena_id", DataType::Utf8, true),
            Field::new("swiss_id", DataType::Utf8, true),
            Field::new("white_player_id", DataType::UInt32, false),
            Field::new("black_player_id", DataType::UInt32, false),
            Field::new("white_bot", DataType::Boolean, false),
            Field::new("black_bot", DataType::Boolean, false),
            Field::new("white_rating", DataType::Int16, true),
            Field::new("black_rating", DataType::Int16, true),
            Field::new("white_rating_diff", DataType::Int16, true),
            Field::new("black_rating_diff", DataType::Int16, true),
            Field::new("result", DataType::Utf8, false),
            Field::new("termination", DataType::Utf8, false),
            Field::new(
                "start",
                DataType::Timestamp(TimeUnit::Millisecond, Some("UTC".into())),
                false,
            ),
            Field::new(
                "last_move",
                DataType::Timestamp(TimeUnit::Millisecond, Some("UTC".into())),
                false,
            ),
            Field::new("clock_initial", DataType::UInt32, true),
            Field::new("clock_increment", DataType::UInt16, true),
            Field::new("white_berserk", DataType::Boolean, false),
            Field::new("black_berserk", DataType::Boolean, false),
            Field::new("fen", DataType::Utf8, true),
            Field::new("plies", DataType::UInt16, false),
            Field::new(
                "draw_offers",
                DataType::List(Arc::new(Field::new_list_field(DataType::UInt16, false))),
                true,
            ),
            Field::new(
                "issues",
                DataType::List(Arc::new(Field::new_list_field(DataType::Utf8, false))),
                false,
            ),
            Field::new("moves", DataType::Binary, false),
            Field::new(
                "eval_cp",
                DataType::List(Arc::new(Field::new_list_field(DataType::Int32, true))),
                true,
            ),
            Field::new(
                "eval_mate",
                DataType::List(Arc::new(Field::new_list_field(DataType::Int32, true))),
                true,
            ),
            Field::new(
                "clocks",
                DataType::List(Arc::new(Field::new_list_field(DataType::Int32, true))),
                true,
            ),
        ]))
    }

    pub fn writer_properties() -> WriterProperties {
        let zstd1 = Compression::ZSTD(ZstdLevel::try_new(1).unwrap());
        let zstd3 = Compression::ZSTD(ZstdLevel::try_new(3).unwrap());
        let zstd15 = Compression::ZSTD(ZstdLevel::try_new(15).unwrap());
        let zstd19 = Compression::ZSTD(ZstdLevel::try_new(19).unwrap());

        WriterProperties::builder()
            .set_statistics_enabled(EnabledStatistics::Page)
            .set_compression(zstd3)
            .set_dictionary_enabled(false)
            // id: 6.00 B/game
            .set_column_compression(ColumnPath::from("id"), zstd15)
            // variant: 0.002 B/game
            .set_column_dictionary_enabled(ColumnPath::from("variant"), true)
            // speed: 0.002 B/game
            .set_column_dictionary_enabled(ColumnPath::from("speed"), true)
            // {arena,swiss}_id: 0.16 B/game
            .set_column_dictionary_enabled(ColumnPath::from("arena_id"), true)
            .set_column_dictionary_enabled(ColumnPath::from("swiss_id"), true)
            // {white,black}_player_id: 5.87 B/game
            .set_column_dictionary_enabled(ColumnPath::from("white_player_id"), true)
            .set_column_dictionary_enabled(ColumnPath::from("black_player_id"), true)
            .set_column_dictionary_page_size_limit(ColumnPath::from("white_player_id"), 64 << 20)
            .set_column_dictionary_page_size_limit(ColumnPath::from("black_player_id"), 64 << 20)
            // {white,black}_bot: 0.03 B/game
            // {white,black}_rating: 2.82 B/game
            .set_column_compression(ColumnPath::from("white_rating"), zstd15)
            .set_column_compression(ColumnPath::from("black_rating"), zstd15)
            .set_column_encoding(
                ColumnPath::from("white_rating"),
                Encoding::BYTE_STREAM_SPLIT,
            )
            .set_column_encoding(
                ColumnPath::from("black_rating"),
                Encoding::BYTE_STREAM_SPLIT,
            )
            // {white,black}_rating_diff: 1.47 B/game
            .set_column_compression(ColumnPath::from("white_rating_diff"), zstd15)
            .set_column_compression(ColumnPath::from("black_rating_diff"), zstd15)
            .set_column_encoding(
                ColumnPath::from("white_rating_diff"),
                Encoding::BYTE_STREAM_SPLIT,
            )
            .set_column_encoding(
                ColumnPath::from("black_rating_diff"),
                Encoding::BYTE_STREAM_SPLIT,
            )
            // result: 0.32 B/game
            .set_column_dictionary_enabled(ColumnPath::from("result"), true)
            // termination: 0.32 B/game
            .set_column_dictionary_enabled(ColumnPath::from("termination"), true)
            // start: 2.08 B/game
            .set_column_compression(ColumnPath::from("start"), zstd15)
            .set_column_encoding(ColumnPath::from("start"), Encoding::DELTA_BINARY_PACKED)
            // last_move: 2.08 B/game
            .set_column_compression(ColumnPath::from("last_move"), zstd15)
            .set_column_encoding(ColumnPath::from("last_move"), Encoding::DELTA_BINARY_PACKED)
            // clock_initial: 0.18 B/game
            .set_column_dictionary_enabled(ColumnPath::from("clock_initial"), true)
            // clock_increment: 0.16 B/game
            .set_column_compression(ColumnPath::from("clock_increment"), zstd15)
            .set_column_encoding(
                ColumnPath::from("clock_increment"),
                Encoding::BYTE_STREAM_SPLIT,
            )
            // {white,black}_berserk: 0.04 B/game
            // fen: 0.01 B/game
            .set_column_dictionary_enabled(ColumnPath::from("fen"), true)
            // plies: 0.88 B/game
            .set_column_encoding(ColumnPath::from("plies"), Encoding::BYTE_STREAM_SPLIT)
            // draw_offers: 0.05 B/game
            .set_column_dictionary_enabled(ColumnPath::from("draw_offers.list.item"), true)
            // issues: 0.002 B/game
            .set_column_dictionary_enabled(ColumnPath::from("issues.list.item"), true)
            // moves: 50.55 B/game
            .set_column_compression(ColumnPath::from("moves"), Compression::UNCOMPRESSED)
            .set_column_encoding(ColumnPath::from("moves"), Encoding::DELTA_LENGTH_BYTE_ARRAY)
            // eval_cp, eval_meta: 8.84 B/game
            .set_column_compression(ColumnPath::from("eval_cp.list.item"), zstd19)
            .set_column_compression(ColumnPath::from("eval_mate.list.item"), zstd19)
            .set_column_encoding(
                ColumnPath::from("eval_cp.list.item"),
                Encoding::BYTE_STREAM_SPLIT,
            )
            .set_column_encoding(
                ColumnPath::from("eval_mate.list.item"),
                Encoding::BYTE_STREAM_SPLIT,
            )
            // clocks: 31.54 B/game
            .set_column_compression(ColumnPath::from("clocks.list.item"), zstd1)
            .set_column_encoding(
                ColumnPath::from("clocks.list.item"),
                Encoding::BYTE_STREAM_SPLIT,
            )
            .build()
    }

    pub fn take_record_batch(&mut self) -> RecordBatch {
        RecordBatch::try_new(
            Self::schema(),
            vec![
                Arc::new(self.id.finish()),
                Arc::new(self.variant.finish()),
                Arc::new(self.speed.finish()),
                Arc::new(self.arena_id.finish()),
                Arc::new(self.swiss_id.finish()),
                Arc::new(self.player_id.white.finish()),
                Arc::new(self.player_id.black.finish()),
                Arc::new(self.bot.white.finish()),
                Arc::new(self.bot.black.finish()),
                Arc::new(self.rating.white.finish()),
                Arc::new(self.rating.black.finish()),
                Arc::new(self.rating_diff.white.finish()),
                Arc::new(self.rating_diff.black.finish()),
                Arc::new(self.result.finish()),
                Arc::new(self.termination.finish()),
                Arc::new(self.start.finish()),
                Arc::new(self.last_move.finish()),
                Arc::new(self.clock_initial.finish()),
                Arc::new(self.clock_increment.finish()),
                Arc::new(self.berserk.white.finish()),
                Arc::new(self.berserk.black.finish()),
                Arc::new(self.fen.finish()),
                Arc::new(self.plies.finish()),
                Arc::new(self.draw_offers.finish()),
                Arc::new(self.issues.finish()),
                Arc::new(self.moves.finish()),
                Arc::new(self.eval_cp.finish()),
                Arc::new(self.eval_mate.finish()),
                Arc::new(self.clocks.finish()),
            ],
        )
        .expect("record batch")
    }
}
