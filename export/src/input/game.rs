use anyhow::{Context as _, anyhow, bail, ensure};
use mongodb::bson::{DateTime, Document, doc};
use serde::Deserialize;
use shakmaty::{
    ByColor, CastlingMode, Color, EnPassantMode, Move, PositionError,
    fen::Fen,
    san::San,
    variant::{Variant, VariantPosition},
};

use crate::input::{
    Analysis, BinaryPgnMoves, Centis, Clock, ClockHistory, DrawOffers, GameId, HuffmanMoves,
    UserId, draw_offers::DRAW_OFFERS_RECORDED_SINCE,
};

#[derive(Debug, Copy, Clone, Deserialize)]
#[serde(try_from = "i32")]
pub enum LilaStatus {
    Created = 10,
    Started = 20,
    Aborted = 25,
    Mate = 30,
    Resign = 31,
    Stalemate = 32,
    Timeout = 33,
    Draw = 34,
    OutOfTime = 35,
    Cheat = 36,
    NoStart = 37,
    UnknownFinish = 38,
    InsufficientMaterialClaim = 39,
    VariantEnd = 60,
}

impl TryFrom<i32> for LilaStatus {
    type Error = anyhow::Error;

    fn try_from(value: i32) -> Result<Self, Self::Error> {
        Ok(match value {
            10 => LilaStatus::Created,
            20 => LilaStatus::Started,
            25 => LilaStatus::Aborted,
            30 => LilaStatus::Mate,
            31 => LilaStatus::Resign,
            32 => LilaStatus::Stalemate,
            33 => LilaStatus::Timeout,
            34 => LilaStatus::Draw,
            35 => LilaStatus::OutOfTime,
            36 => LilaStatus::Cheat,
            37 => LilaStatus::NoStart,
            38 => LilaStatus::UnknownFinish,
            39 => LilaStatus::InsufficientMaterialClaim,
            60 => LilaStatus::VariantEnd,
            _ => bail!("invalid status: {}", value),
        })
    }
}

pub enum Moves {
    Sans(Vec<San>),
    Huffman(Vec<Move>),
}

#[derive(Debug, Copy, Clone, Default, Deserialize, PartialEq, Eq, Hash)]
#[serde(try_from = "i32")]
pub enum LilaVariant {
    #[default]
    Standard = 1,
    Chess960 = 2,
    FromPosition = 3,
    KingOfTheHill = 4,
    ThreeCheck = 5,
    Antichess = 6,
    Atomic = 7,
    Horde = 8,
    RacingKings = 9,
    Crazyhouse = 10,
}

impl LilaVariant {
    pub const ALL: [LilaVariant; 10] = [
        LilaVariant::Standard,
        LilaVariant::Chess960,
        LilaVariant::FromPosition,
        LilaVariant::KingOfTheHill,
        LilaVariant::ThreeCheck,
        LilaVariant::Antichess,
        LilaVariant::Atomic,
        LilaVariant::Horde,
        LilaVariant::RacingKings,
        LilaVariant::Crazyhouse,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            LilaVariant::Standard => "standard",
            LilaVariant::Chess960 => "chess960",
            LilaVariant::FromPosition => "fromPosition",
            LilaVariant::KingOfTheHill => "kingOfTheHill",
            LilaVariant::ThreeCheck => "threeCheck",
            LilaVariant::Antichess => "antichess",
            LilaVariant::Atomic => "atomic",
            LilaVariant::Horde => "horde",
            LilaVariant::RacingKings => "racingKings",
            LilaVariant::Crazyhouse => "crazyhouse",
        }
    }
}

impl From<LilaVariant> for Variant {
    fn from(variant: LilaVariant) -> Variant {
        match variant {
            LilaVariant::Standard | LilaVariant::Chess960 | LilaVariant::FromPosition => {
                Variant::Chess
            }
            LilaVariant::KingOfTheHill => Variant::KingOfTheHill,
            LilaVariant::ThreeCheck => Variant::ThreeCheck,
            LilaVariant::Antichess => Variant::Antichess,
            LilaVariant::Atomic => Variant::Atomic,
            LilaVariant::Horde => Variant::Horde,
            LilaVariant::RacingKings => Variant::RacingKings,
            LilaVariant::Crazyhouse => Variant::Crazyhouse,
        }
    }
}

impl TryFrom<i32> for LilaVariant {
    type Error = anyhow::Error;

    fn try_from(value: i32) -> Result<Self, Self::Error> {
        Ok(match value {
            1 => LilaVariant::Standard,
            2 => LilaVariant::Chess960,
            3 => LilaVariant::FromPosition,
            4 => LilaVariant::KingOfTheHill,
            5 => LilaVariant::ThreeCheck,
            6 => LilaVariant::Antichess,
            7 => LilaVariant::Atomic,
            8 => LilaVariant::Horde,
            9 => LilaVariant::RacingKings,
            10 => LilaVariant::Crazyhouse,
            _ => bail!("invalid variant id: {}", value),
        })
    }
}

#[derive(Debug, Default, Deserialize, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ply(pub u16);

#[derive(Debug, Deserialize)]
pub struct RawGame {
    #[serde(rename = "_id")]
    pub id: GameId,
    #[serde(rename = "ca")]
    pub start: DateTime,
    #[serde(rename = "ua")]
    pub last_move: DateTime,
    #[serde(rename = "s")]
    pub status: LilaStatus,
    #[serde(rename = "w")]
    pub white_winner: Option<bool>,
    #[serde(default, rename = "v")]
    pub variant: LilaVariant,
    #[serde(rename = "t")]
    pub ply: Ply,
    #[serde(default, rename = "st")]
    pub start_ply: Ply,
    #[serde(rename = "if")]
    pub initial_fen: Option<Fen>,

    #[serde(rename = "hp")]
    pub huffman_moves: Option<HuffmanMoves>,
    #[serde(default, rename = "pg")]
    pub binary_pgn_moves: BinaryPgnMoves,

    #[serde(rename = "c")]
    pub clock: Option<Clock>,
    #[serde(rename = "cw")]
    pub white_clock_history: Option<ClockHistory>,
    #[serde(rename = "cb")]
    pub black_clock_history: Option<ClockHistory>,

    #[serde(default, rename = "us")]
    pub user_ids: Vec<UserId>,
    #[serde(default, rename = "p0")]
    pub white_player: RawPlayer,
    #[serde(default, rename = "p1")]
    pub black_player: RawPlayer,

    #[serde(rename = "tid")]
    pub arena_id: Option<String>,
    #[serde(rename = "iid")]
    pub swiss_id: Option<String>,

    #[serde(default, rename = "do")]
    pub draw_offers: DrawOffers,

    #[serde(default, rename = "an")]
    pub analysed: bool,
    #[serde(skip)]
    pub analysis: Option<Analysis>,
}

impl RawGame {
    pub fn user_id(&self, color: Color) -> Option<&UserId> {
        self.user_ids
            .get(color.fold_wb(0, 1))
            .filter(|user_id| !user_id.as_str().is_empty())
    }

    pub fn player(&self, color: Color) -> &RawPlayer {
        color.fold_wb(&self.white_player, &self.black_player)
    }

    pub fn winner(&self) -> Option<Color> {
        self.white_winner.map(Color::from_white)
    }

    pub fn clock_history(&self) -> anyhow::Result<Option<ByColor<Vec<Centis>>>> {
        let (Some(clock), Some(white), Some(black)) = (
            self.clock,
            &self.white_clock_history,
            &self.black_clock_history,
        ) else {
            return Ok(None);
        };

        let flagged = matches!(self.status, LilaStatus::OutOfTime)
            .then(|| Color::from_white(self.ply.0.is_multiple_of(2)));

        Ok(Some(ByColor {
            white: white.decode(clock.limit(), flagged == Some(Color::White))?,
            black: black.decode(clock.limit(), flagged == Some(Color::Black))?,
        }))
    }

    pub fn initial_position(&self) -> anyhow::Result<VariantPosition> {
        Ok(match &self.initial_fen {
            None => VariantPosition::new(self.variant.into()),
            Some(fen) => VariantPosition::from_setup(
                self.variant.into(),
                fen.clone().into_setup(),
                CastlingMode::Chess960,
            )
            .or_else(PositionError::ignore_invalid_castling_rights)
            .map_err(|err| anyhow!("invalid initial fen {fen}: {err}"))?,
        })
    }

    pub fn normalized_fen(&self) -> anyhow::Result<Option<Fen>> {
        if self.variant == LilaVariant::Standard {
            return Ok(None);
        }
        Ok(Some(Fen::from_position(
            &self.initial_position()?,
            EnPassantMode::Legal,
        )))
    }

    pub fn plies(&self) -> anyhow::Result<u16> {
        self.ply
            .0
            .checked_sub(self.start_ply.0)
            .context("start ply after last ply")
    }

    pub fn moves(&self) -> anyhow::Result<Moves> {
        let plies = self.plies()?;
        Ok(match &self.huffman_moves {
            Some(huffman_moves) => {
                ensure!(
                    self.variant == LilaVariant::Standard && self.initial_fen.is_none(),
                    "huffman moves in {:?} game",
                    self.variant
                );
                Moves::Huffman(huffman_moves.decode(plies)?)
            }
            None => Moves::Sans(self.binary_pgn_moves.decode(plies)?),
        })
    }

    pub fn normalized_draw_offers(&self) -> Option<Vec<Ply>> {
        (self.start >= DRAW_OFFERS_RECORDED_SINCE)
            .then(|| self.draw_offers.normalized_plies(self.start_ply))
    }

    pub fn projection() -> Document {
        doc! {
            "ca": 1,
            "ua": 1,
            "s": 1,
            "w": 1,
            "v": 1,
            "t": 1,
            "st": 1,
            "if": 1,
            "hp": 1,
            "pg": 1,
            "c": 1,
            "cw": 1,
            "cb": 1,
            "cd": 1,
            "us": 1,
            "p0": 1,
            "p1": 1,
            "tid": 1,
            "iid": 1,
            "do": 1,
            "an": 1,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct RawPlayer {
    #[serde(rename = "e")]
    rating: Option<i32>,
    #[serde(rename = "d")]
    rating_diff: Option<i32>,
    #[serde(default, rename = "be")]
    berserked: bool,
}

impl RawPlayer {
    pub fn rating(&self) -> Option<i16> {
        self.rating
            .filter(|rating| (0..=4000).contains(rating))
            .and_then(|rating| i16::try_from(rating).ok())
    }

    pub fn rating_diff(&self) -> Option<i16> {
        self.rating_diff
            .filter(|diff| (-1000..=1000).contains(diff))
            .and_then(|diff| i16::try_from(diff).ok())
    }

    pub fn berserked(&self) -> bool {
        self.berserked
    }
}
