use std::sync::Arc;

use arrow::{
    array::{
        ArrayBuilder as _, BinaryBuilder, BooleanBuilder, Int16Builder, Int32Builder, ListBuilder,
        RecordBatch, StringBuilder, TimestampMillisecondBuilder, UInt8Builder, UInt16Builder,
        UInt32Builder,
    },
    datatypes::{DataType, Field, Schema, SchemaRef, TimeUnit},
};
use bson::DateTime;
use parquet::{
    basic::{Compression, Encoding, ZstdLevel},
    file::properties::{EnabledStatistics, WriterProperties},
    schema::types::ColumnPath,
};
use shakmaty::{ByColor, Color};

use crate::{
    input::{Clock, GameId, LilaStatus, LilaVariant, Ply, Speed},
    output::PlayerId,
};

#[derive(Debug, Copy, Clone)]
pub enum GameResult {
    White,
    Draw,
    Black,
}

impl GameResult {
    pub fn from_winner(winner: Option<Color>) -> GameResult {
        match winner {
            Some(Color::White) => GameResult::White,
            Some(Color::Black) => GameResult::Black,
            None => GameResult::Draw,
        }
    }

    pub fn as_pgn(self) -> &'static str {
        match self {
            GameResult::White => "1-0",
            GameResult::Draw => "1/2-1/2",
            GameResult::Black => "0-1",
        }
    }
}

#[derive(Debug, Copy, Clone)]
pub enum Termination {
    Normal,
    TimeForfeit,
    Abandoned,
    RulesInfraction,
    InsufficientMaterial,
    Unknown,
}

impl Termination {
    pub fn from_status(status: LilaStatus) -> Option<Termination> {
        Some(match status {
            LilaStatus::Created | LilaStatus::Started | LilaStatus::Aborted => return None,
            LilaStatus::Mate
            | LilaStatus::Resign
            | LilaStatus::Stalemate
            | LilaStatus::Draw
            | LilaStatus::VariantEnd => Termination::Normal,
            LilaStatus::Timeout | LilaStatus::OutOfTime => Termination::TimeForfeit,
            LilaStatus::NoStart => Termination::Abandoned,
            LilaStatus::Cheat => Termination::RulesInfraction,
            LilaStatus::InsufficientMaterialClaim => Termination::InsufficientMaterial,
            LilaStatus::UnknownFinish => Termination::Unknown,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Termination::Normal => "Normal",
            Termination::TimeForfeit => "Time forfeit",
            Termination::Abandoned => "Abandoned",
            Termination::RulesInfraction => "Rules infraction",
            Termination::InsufficientMaterial => "Insufficient material",
            Termination::Unknown => "Unknown",
        }
    }
}

#[derive(Debug, Copy, Clone)]
pub enum Issue {
    IllegalMove,
    SelfPlay,
    MovesAfterEnd,
    ResultWrong,
    ResultSuspect,
    FenCastlingWrong,
    RatingSuspect,
    EvalWrong,
    EvalSuspect,
}

impl Issue {
    pub fn as_str(self) -> &'static str {
        match self {
            Issue::IllegalMove => "illegal_move",
            Issue::SelfPlay => "self_play",
            Issue::MovesAfterEnd => "moves_after_end",
            Issue::ResultWrong => "result_wrong",
            Issue::ResultSuspect => "result_suspect",
            Issue::FenCastlingWrong => "fen_castling_wrong",
            Issue::RatingSuspect => "rating_suspect",
            Issue::EvalWrong => "eval_wrong",
            Issue::EvalSuspect => "eval_suspect",
        }
    }
}

pub struct Game {
    pub id: GameId,
    pub variant: LilaVariant,
    pub arena_id: Option<String>,
    pub swiss_id: Option<String>,
    pub player_id: ByColor<PlayerId>,
    pub bot: ByColor<bool>,
    pub rating: ByColor<Option<i16>>,
    pub rating_diff: ByColor<Option<i16>>,
    pub result: GameResult,
    pub termination: Termination,
    pub start: DateTime,
    pub last_move: DateTime,
    pub clock: Option<Clock>,
    pub berserk: ByColor<bool>,
    pub fen: Option<String>,
    pub plies: u16,
    pub draw_offers: Option<ByColor<Vec<Ply>>>,
    pub issues: Vec<Issue>,
    pub moves: Vec<u8>,
    pub eval_cp: Option<Vec<Option<i32>>>,
    pub eval_mate: Option<Vec<Option<i16>>>,
    pub clocks: Option<Vec<i32>>,
}

impl Game {
    pub fn speed(&self) -> Speed {
        self.clock.map_or(Speed::Correspondence, Clock::speed)
    }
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
    clock_increment: UInt8Builder,
    berserk: ByColor<BooleanBuilder>,
    fen: StringBuilder,
    plies: UInt16Builder,
    draw_offers: ByColor<ListBuilder<UInt16Builder>>,
    issues: ListBuilder<StringBuilder>,
    moves: BinaryBuilder,
    eval_cp: ListBuilder<Int32Builder>,
    eval_mate: ListBuilder<Int16Builder>,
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
            start: TimestampMillisecondBuilder::new().with_timezone("UTC"),
            last_move: TimestampMillisecondBuilder::new().with_timezone("UTC"),
            clock_initial: UInt32Builder::new(),
            clock_increment: UInt8Builder::new(),
            berserk: ByColor::new_with(|_| BooleanBuilder::new()),
            fen: StringBuilder::new(),
            plies: UInt16Builder::new(),
            draw_offers: ByColor::new_with(|_| {
                ListBuilder::new(UInt16Builder::new())
                    .with_field(Field::new_list_field(DataType::UInt16, false))
            }),
            issues: ListBuilder::new(StringBuilder::new())
                .with_field(Field::new_list_field(DataType::Utf8, false)),
            moves: BinaryBuilder::new(),
            eval_cp: ListBuilder::new(Int32Builder::new()),
            eval_mate: ListBuilder::new(Int16Builder::new()),
            clocks: ListBuilder::new(Int32Builder::new()),
        }
    }

    pub fn push(&mut self, game: &Game) {
        self.id.append_value(game.id.as_str());
        self.variant.append_value(game.variant.as_str());
        self.speed.append_value(game.speed().as_str());
        self.arena_id.append_option(game.arena_id.as_deref());
        self.swiss_id.append_option(game.swiss_id.as_deref());
        for (id_column, id) in self.player_id.as_mut().zip(game.player_id) {
            id_column.append_value(u32::from(id));
        }
        for (bot_column, bot) in self.bot.as_mut().zip(game.bot) {
            bot_column.append_value(bot);
        }
        for (rating_column, rating) in self.rating.as_mut().zip(game.rating) {
            rating_column.append_option(rating);
        }
        for (rating_diff_column, rating_diff) in self.rating_diff.as_mut().zip(game.rating_diff) {
            rating_diff_column.append_option(rating_diff);
        }
        self.result.append_value(game.result.as_pgn());
        self.termination.append_value(game.termination.as_str());
        self.start.append_value(game.start.timestamp_millis());
        self.last_move
            .append_value(game.last_move.timestamp_millis());
        self.clock_initial
            .append_option(game.clock.map(|clock| clock.limit_seconds));
        self.clock_increment
            .append_option(game.clock.map(|clock| clock.increment_seconds));
        for (berserk_column, berserk) in self.berserk.as_mut().zip(game.berserk) {
            berserk_column.append_value(berserk);
        }
        self.fen.append_option(game.fen.as_deref());
        self.plies.append_value(game.plies);
        self.push_draw_offers(game.draw_offers.as_ref());
        for issue in &game.issues {
            self.issues.values().append_value(issue.as_str());
        }
        self.issues.append(true);
        self.moves.append_value(&game.moves);
        self.eval_cp
            .append_option(game.eval_cp.as_deref().map(|evals| evals.iter().copied()));
        self.eval_mate
            .append_option(game.eval_mate.as_deref().map(|evals| evals.iter().copied()));
        self.clocks.append_option(
            game.clocks
                .as_ref()
                .map(|clocks| clocks.iter().copied().map(Some)),
        );
    }

    fn push_draw_offers(&mut self, draw_offers: Option<&ByColor<Vec<Ply>>>) {
        for (color, column) in self.draw_offers.as_mut().zip_color() {
            match draw_offers {
                Some(draw_offers) => {
                    for ply in draw_offers.get(color) {
                        column.values().append_value(ply.0);
                    }
                    column.append(true);
                }
                None => column.append_null(),
            }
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
            Field::new("clock_increment", DataType::UInt8, true),
            Field::new("white_berserk", DataType::Boolean, false),
            Field::new("black_berserk", DataType::Boolean, false),
            Field::new("fen", DataType::Utf8, true),
            Field::new("plies", DataType::UInt16, false),
            Field::new(
                "white_draw_offers",
                DataType::List(Arc::new(Field::new_list_field(DataType::UInt16, false))),
                true,
            ),
            Field::new(
                "black_draw_offers",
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
                DataType::List(Arc::new(Field::new_list_field(DataType::Int16, true))),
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
            .set_column_dictionary_enabled(ColumnPath::from("white_draw_offers.list.item"), true)
            .set_column_dictionary_enabled(ColumnPath::from("black_draw_offers.list.item"), true)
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

    pub fn len(&self) -> usize {
        self.id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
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
                Arc::new(self.draw_offers.white.finish()),
                Arc::new(self.draw_offers.black.finish()),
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
