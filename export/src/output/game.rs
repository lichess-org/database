use std::sync::Arc;

use arrow::{
    array::{
        ArrayBuilder as _, BinaryBuilder, BooleanBuilder, Int16Builder, Int32Builder, ListBuilder,
        RecordBatch, StringBuilder, TimestampMillisecondBuilder, UInt16Builder, UInt32Builder,
    },
    datatypes::{DataType, Field, SchemaRef, TimeUnit},
};
use mongodb::bson::DateTime;
use parquet::{basic::Encoding, file::properties::WriterProperties};
use shakmaty::{ByColor, KnownOutcome, packed::PackedMoves};

use crate::{
    input::{Clock, GameId, LilaStatus, LilaVariant, Ply, Speed},
    output::{
        PlayerId,
        columns::{self, Column, list},
    },
};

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

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Issue {
    IllegalMove,
    MissingMoves,
    SelfPlay,
    MovesAfterEnd,
    ResultWrong,
    ResultSuspect,
    FenCastlingWrong,
    VariantWrong,
    LastMoveFallback,
    RatingSuspect,
    EvalWrong,
    EvalSuspect,
}

impl Issue {
    pub fn as_str(self) -> &'static str {
        match self {
            Issue::IllegalMove => "illegal_move",
            Issue::MissingMoves => "missing_moves",
            Issue::SelfPlay => "self_play",
            Issue::MovesAfterEnd => "moves_after_end",
            Issue::ResultWrong => "result_wrong",
            Issue::ResultSuspect => "result_suspect",
            Issue::FenCastlingWrong => "fen_castling_wrong",
            Issue::VariantWrong => "variant_wrong",
            Issue::LastMoveFallback => "last_move_fallback",
            Issue::RatingSuspect => "rating_suspect",
            Issue::EvalWrong => "eval_wrong",
            Issue::EvalSuspect => "eval_suspect",
        }
    }
}

const ROW_GROUP_SIZE: usize = 1 << 20;

pub struct Game {
    pub id: GameId,
    pub variant: LilaVariant,
    pub arena_id: Option<String>,
    pub swiss_id: Option<String>,
    pub player_id: ByColor<PlayerId>,
    pub bot: ByColor<bool>,
    pub rating: ByColor<Option<i16>>,
    pub rating_diff: ByColor<Option<i16>>,
    pub result: KnownOutcome,
    pub termination: Termination,
    pub start: DateTime,
    pub last_move: DateTime,
    pub clock: Option<Clock>,
    pub berserk: ByColor<bool>,
    pub fen: Option<String>,
    pub plies: u16,
    pub draw_offers: Option<Vec<Ply>>,
    pub issues: Vec<Issue>,
    pub moves: PackedMoves,
    pub eval_cp: Option<Vec<Option<i32>>>,
    pub eval_mate: Option<Vec<Option<i16>>>,
    pub move_times: Option<Vec<Option<i32>>>,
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
    clock_increment: UInt16Builder,
    berserk: ByColor<BooleanBuilder>,
    fen: StringBuilder,
    plies: UInt16Builder,
    draw_offers: ListBuilder<UInt16Builder>,
    issues: ListBuilder<StringBuilder>,
    moves: BinaryBuilder,
    eval_cp: ListBuilder<Int32Builder>,
    eval_mate: ListBuilder<Int16Builder>,
    move_times: ListBuilder<Int32Builder>,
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
            clock_increment: UInt16Builder::new(),
            berserk: ByColor::new_with(|_| BooleanBuilder::new()),
            fen: StringBuilder::new(),
            plies: UInt16Builder::new(),
            draw_offers: ListBuilder::new(UInt16Builder::new())
                .with_field(Field::new_list_field(DataType::UInt16, false)),
            issues: ListBuilder::new(StringBuilder::new())
                .with_field(Field::new_list_field(DataType::Utf8, false)),
            moves: BinaryBuilder::new(),
            eval_cp: ListBuilder::new(Int32Builder::new()),
            eval_mate: ListBuilder::new(Int16Builder::new()),
            move_times: ListBuilder::new(Int32Builder::new()),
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
        self.result.append_value(game.result.as_str());
        self.termination.append_value(game.termination.as_str());
        self.start.append_value(game.start.timestamp_millis());
        self.last_move
            .append_value(game.last_move.timestamp_millis());
        self.clock_initial
            .append_option(game.clock.map(|clock| clock.limit_seconds));
        self.clock_increment
            .append_option(game.clock.map(|clock| u16::from(clock.increment_seconds)));
        for (berserk_column, berserk) in self.berserk.as_mut().zip(game.berserk) {
            berserk_column.append_value(berserk);
        }
        self.fen.append_option(game.fen.as_deref());
        self.plies.append_value(game.plies);
        self.draw_offers.append_option(
            game.draw_offers
                .as_deref()
                .map(|plies| plies.iter().map(|ply| Some(ply.0))),
        );
        self.issues
            .append_value(game.issues.iter().map(|issue| Some(issue.as_str())));
        self.moves.append_value(game.moves.as_bytes());
        self.eval_cp
            .append_option(game.eval_cp.as_deref().map(|evals| evals.iter().copied()));
        self.eval_mate
            .append_option(game.eval_mate.as_deref().map(|evals| evals.iter().copied()));
        self.move_times.append_option(
            game.move_times
                .as_deref()
                .map(|move_times| move_times.iter().copied()),
        );
    }

    fn columns() -> [Column; 29] {
        [
            // id: 6.00 B/game
            Column::new("id", DataType::Utf8, false).zstd(15),
            // variant: 0.002 B/game
            Column::new("variant", DataType::Utf8, false).dictionary(),
            // speed: 0.002 B/game
            Column::new("speed", DataType::Utf8, false).dictionary(),
            // {arena,swiss}_id: 0.16 B/game
            Column::new("arena_id", DataType::Utf8, true).dictionary(),
            Column::new("swiss_id", DataType::Utf8, true).dictionary(),
            // {white,black}_player_id: 5.87 B/game
            Column::new("white_player_id", DataType::UInt32, false)
                .dictionary()
                .dictionary_page_size_limit(64 << 20),
            Column::new("black_player_id", DataType::UInt32, false)
                .dictionary()
                .dictionary_page_size_limit(64 << 20),
            // {white,black}_bot: 0.03 B/game
            Column::new("white_bot", DataType::Boolean, false),
            Column::new("black_bot", DataType::Boolean, false),
            // {white,black}_rating: 2.82 B/game
            Column::new("white_rating", DataType::Int16, true)
                .encoding(Encoding::BYTE_STREAM_SPLIT)
                .zstd(15),
            Column::new("black_rating", DataType::Int16, true)
                .encoding(Encoding::BYTE_STREAM_SPLIT)
                .zstd(15),
            // {white,black}_rating_diff: 1.47 B/game
            Column::new("white_rating_diff", DataType::Int16, true)
                .encoding(Encoding::BYTE_STREAM_SPLIT)
                .zstd(15),
            Column::new("black_rating_diff", DataType::Int16, true)
                .encoding(Encoding::BYTE_STREAM_SPLIT)
                .zstd(15),
            // result: 0.32 B/game
            Column::new("result", DataType::Utf8, false).dictionary(),
            // termination: 0.32 B/game
            Column::new("termination", DataType::Utf8, false).dictionary(),
            // start: 2.08 B/game
            Column::new(
                "start",
                DataType::Timestamp(TimeUnit::Millisecond, Some("UTC".into())),
                false,
            )
            .encoding(Encoding::DELTA_BINARY_PACKED)
            .zstd(15),
            // last_move: 0.12 B/game
            Column::new(
                "last_move",
                DataType::Timestamp(TimeUnit::Millisecond, Some("UTC".into())),
                false,
            )
            .encoding(Encoding::DELTA_BINARY_PACKED)
            .zstd(15),
            // clock_initial: 0.18 B/game
            Column::new("clock_initial", DataType::UInt32, true).dictionary(),
            // clock_increment: 0.16 B/game
            Column::new("clock_increment", DataType::UInt16, true)
                .encoding(Encoding::BYTE_STREAM_SPLIT)
                .zstd(15),
            // {white,black}_berserk: 0.04 B/game
            Column::new("white_berserk", DataType::Boolean, false),
            Column::new("black_berserk", DataType::Boolean, false),
            // fen: 0.01 B/game
            Column::new("fen", DataType::Utf8, true).dictionary(),
            // plies: 0.88 B/game
            Column::new("plies", DataType::UInt16, false).encoding(Encoding::BYTE_STREAM_SPLIT),
            // draw_offers: 0.05 B/game
            Column::new("draw_offers", list(DataType::UInt16, false), true).dictionary(),
            // issues: 0.002 B/game
            Column::new("issues", list(DataType::Utf8, false), false).dictionary(),
            // moves: 50.55 B/game
            Column::new("moves", DataType::Binary, false)
                .encoding(Encoding::DELTA_LENGTH_BYTE_ARRAY)
                .uncompressed(),
            // eval_cp, eval_mate: 8.84 B/game
            Column::new("eval_cp", list(DataType::Int32, true), true)
                .encoding(Encoding::BYTE_STREAM_SPLIT)
                .zstd(19),
            Column::new("eval_mate", list(DataType::Int16, true), true)
                .encoding(Encoding::BYTE_STREAM_SPLIT)
                .zstd(19),
            // move_times: 31.54 B/game
            Column::new("move_times", list(DataType::Int32, true), true)
                .encoding(Encoding::BYTE_STREAM_SPLIT)
                .zstd(1),
        ]
    }

    pub fn schema() -> SchemaRef {
        columns::schema(&Self::columns())
    }

    pub fn writer_properties() -> WriterProperties {
        columns::writer_properties(
            &Self::columns(),
            WriterProperties::builder().set_max_row_group_row_count(Some(ROW_GROUP_SIZE)),
        )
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
                Arc::new(self.draw_offers.finish()),
                Arc::new(self.issues.finish()),
                Arc::new(self.moves.finish()),
                Arc::new(self.eval_cp.finish()),
                Arc::new(self.eval_mate.finish()),
                Arc::new(self.move_times.finish()),
            ],
        )
        .expect("record batch")
    }
}

#[cfg(test)]
mod tests {
    use shakmaty::Color;

    use super::*;
    use crate::output::columns::tests::{assert_leaf_paths, roundtrip};

    fn date_time(s: &str) -> DateTime {
        DateTime::parse_rfc3339_str(s).unwrap()
    }

    #[test]
    fn test_leaf_paths() {
        assert_leaf_paths(&GameColumns::columns());
    }

    #[test]
    fn test_roundtrip() {
        let full = Game {
            id: "abcdefgh".parse().unwrap(),
            variant: LilaVariant::Chess960,
            arena_id: Some("arena123".to_owned()),
            swiss_id: Some("swiss456".to_owned()),
            player_id: ByColor {
                white: PlayerId(1),
                black: PlayerId(2),
            },
            bot: ByColor {
                white: true,
                black: false,
            },
            rating: ByColor {
                white: Some(1500),
                black: Some(1600),
            },
            rating_diff: ByColor {
                white: Some(-5),
                black: Some(6),
            },
            result: KnownOutcome::Decisive {
                winner: Color::Black,
            },
            termination: Termination::TimeForfeit,
            start: date_time("2026-11-01T10:00:00Z"),
            last_move: date_time("2026-11-01T10:05:00Z"),
            clock: Some(Clock {
                limit_seconds: 180,
                increment_seconds: 2,
            }),
            berserk: ByColor {
                white: false,
                black: true,
            },
            fen: Some("bbnrkrqn/pppppppp/8/8/8/8/PPPPPPPP/BBNRKRQN w KQkq - 0 1".to_owned()),
            plies: 3,
            draw_offers: Some(vec![Ply(2)]),
            issues: vec![Issue::SelfPlay, Issue::ResultSuspect],
            moves: PackedMoves::encoder().finish(),
            eval_cp: Some(vec![None, Some(10), Some(20), None]),
            eval_mate: Some(vec![Some(7), None, None, Some(-1)]),
            move_times: Some(vec![Some(2), Some(3), Some(4), None]),
        };
        let empty = Game {
            id: "ABCDEFGH".parse().unwrap(),
            variant: LilaVariant::Standard,
            arena_id: None,
            swiss_id: None,
            player_id: ByColor {
                white: PlayerId(2),
                black: PlayerId(1),
            },
            bot: ByColor {
                white: false,
                black: true,
            },
            rating: ByColor {
                white: None,
                black: None,
            },
            rating_diff: ByColor {
                white: None,
                black: None,
            },
            result: KnownOutcome::Draw,
            termination: Termination::Normal,
            start: date_time("2026-11-02T00:00:00Z"),
            last_move: date_time("2026-11-30T23:59:59Z"),
            clock: None,
            berserk: ByColor {
                white: true,
                black: false,
            },
            fen: None,
            plies: 0,
            draw_offers: None,
            issues: Vec::new(),
            moves: PackedMoves::encoder().finish(),
            eval_cp: None,
            eval_mate: None,
            move_times: None,
        };

        let mut columns = GameColumns::new();
        columns.push(&full);
        columns.push(&empty);
        let rows = roundtrip(
            &columns.take_record_batch(),
            GameColumns::writer_properties(),
        );

        let expected = [
            ("id", "abcdefgh", "ABCDEFGH"),
            ("variant", "chess960", "standard"),
            ("speed", "blitz", "correspondence"),
            ("arena_id", "arena123", ""),
            ("swiss_id", "swiss456", ""),
            ("white_player_id", "1", "2"),
            ("black_player_id", "2", "1"),
            ("white_bot", "true", "false"),
            ("black_bot", "false", "true"),
            ("white_rating", "1500", ""),
            ("black_rating", "1600", ""),
            ("white_rating_diff", "-5", ""),
            ("black_rating_diff", "6", ""),
            ("result", "0-1", "1/2-1/2"),
            ("termination", "Time forfeit", "Normal"),
            ("start", "2026-11-01T10:00:00", "2026-11-02T00:00:00"),
            ("last_move", "2026-11-01T10:05:00", "2026-11-30T23:59:59"),
            ("clock_initial", "180", ""),
            ("clock_increment", "2", ""),
            ("white_berserk", "false", "true"),
            ("black_berserk", "true", "false"),
            (
                "fen",
                "bbnrkrqn/pppppppp/8/8/8/8/PPPPPPPP/BBNRKRQN w KQkq - 0 1",
                "",
            ),
            ("plies", "3", "0"),
            ("draw_offers", "[2]", ""),
            ("issues", "[self_play, result_suspect]", "[]"),
            ("moves", "01", "01"),
            ("eval_cp", "[, 10, 20, ]", ""),
            ("eval_mate", "[7, , , -1]", ""),
            ("move_times", "[2, 3, 4, ]", ""),
        ];
        let expected_full: Vec<(String, String)> = expected
            .iter()
            .map(|&(name, full, _)| (name.to_owned(), full.to_owned()))
            .collect();
        let expected_empty: Vec<(String, String)> = expected
            .iter()
            .map(|&(name, _, empty)| (name.to_owned(), empty.to_owned()))
            .collect();
        assert_eq!(rows, [expected_full, expected_empty]);
    }
}
