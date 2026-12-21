use std::{sync::Arc, time::Instant};

use arrow::{
    array::{
        BinaryBuilder, BooleanBuilder, Int16Builder, Int32Builder, ListBuilder, RecordBatch,
        StringBuilder, TimestampMillisecondBuilder, UInt16Builder, UInt32Builder,
    },
    datatypes::{DataType, Field, Schema, SchemaRef, TimeUnit},
};
use parquet::file::properties::WriterProperties;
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
        WriterProperties::builder().build()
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
