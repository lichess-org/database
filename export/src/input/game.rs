use anyhow::{Context as _, anyhow, ensure};
use mongodb::bson::{DateTime, Document, doc};
use serde::Deserialize;
use shakmaty::{
    ByColor, CastlingMode, Color, EnPassantMode, Move, PositionError,
    fen::Fen,
    san::SanPlus,
    variant::{Variant, VariantPosition},
};

use crate::{
    input::{
        Analysis, BinaryPgnMoves, Centis, Clock, ClockHistory, DrawOffers, GameId, HuffmanMoves,
        UserId, draw_offers::DRAW_OFFERS_RECORDED_SINCE,
    },
    issues,
    output::Issue,
};

#[derive(Debug, Copy, Clone, Deserialize)]
#[serde(try_from = "i32")]
#[repr(i32)]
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

impl LilaStatus {
    const ALL: [LilaStatus; 14] = [
        LilaStatus::Created,
        LilaStatus::Started,
        LilaStatus::Aborted,
        LilaStatus::Mate,
        LilaStatus::Resign,
        LilaStatus::Stalemate,
        LilaStatus::Timeout,
        LilaStatus::Draw,
        LilaStatus::OutOfTime,
        LilaStatus::Cheat,
        LilaStatus::NoStart,
        LilaStatus::UnknownFinish,
        LilaStatus::InsufficientMaterialClaim,
        LilaStatus::VariantEnd,
    ];
}

impl TryFrom<i32> for LilaStatus {
    type Error = anyhow::Error;

    fn try_from(value: i32) -> anyhow::Result<LilaStatus> {
        LilaStatus::ALL
            .into_iter()
            .find(|&status| status as i32 == value)
            .with_context(|| format!("invalid status: {value}"))
    }
}

pub enum Moves {
    Sans(Vec<SanPlus>),
    Huffman(Vec<Move>),
}

#[derive(Debug, Copy, Clone, Default, Deserialize, PartialEq, Eq, Hash)]
#[serde(try_from = "i32")]
#[repr(i32)]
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

    fn try_from(value: i32) -> anyhow::Result<LilaVariant> {
        LilaVariant::ALL
            .into_iter()
            .find(|&variant| variant as i32 == value)
            .with_context(|| format!("invalid variant id: {value}"))
    }
}

#[derive(Debug, Default, Deserialize, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
#[serde(try_from = "f64")]
pub struct Ply(pub u16);

impl TryFrom<f64> for Ply {
    type Error = anyhow::Error;

    fn try_from(value: f64) -> anyhow::Result<Ply> {
        let ply = value as u16;
        ensure!(f64::from(ply) == value, "invalid ply: {value}");
        Ok(Ply(ply))
    }
}

#[derive(Debug, Deserialize)]
pub struct RawGame {
    #[serde(rename = "_id")]
    pub id: GameId,
    #[serde(rename = "ca")]
    pub start: DateTime,
    #[serde(rename = "ua")]
    pub moved_at: Option<DateTime>,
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

    pub fn last_move(&self) -> DateTime {
        self.moved_at.unwrap_or(self.start)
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

    pub fn plies(&self) -> anyhow::Result<u16> {
        self.ply
            .0
            .checked_sub(self.start_ply.0)
            .context("start ply after last ply")
    }

    pub fn moves(&self, issues: &mut Vec<Issue>) -> anyhow::Result<Moves> {
        let plies = self.plies()?;
        Ok(match &self.huffman_moves {
            Some(huffman_moves) => {
                if self.variant != LilaVariant::Standard {
                    ensure!(
                        issues::maybe_antichess_as_standard(self),
                        "huffman moves in {:?} game",
                        self.variant
                    );
                    issues.push(Issue::VariantWrong);
                }
                ensure!(
                    self.initial_fen.is_none()
                        || Fen::from_position(&self.initial_position()?, EnPassantMode::Legal)
                            == Fen::default(),
                    "huffman moves from a non-standard starting position"
                );
                Moves::Huffman(huffman_moves.decode(plies)?)
            }
            None => Moves::Sans(self.binary_pgn_moves.decode(plies)?),
        })
    }

    pub fn normalized_draw_offers(&self) -> Option<Vec<Ply>> {
        (self.start >= DRAW_OFFERS_RECORDED_SINCE)
            .then(|| self.draw_offers.normalized_plies(self.start_ply, self.ply))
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
            .and_then(|rating| i16::try_from(rating).ok())
            .filter(|rating| (0..=4000).contains(rating))
    }

    pub fn rating_diff(&self) -> Option<i16> {
        self.rating_diff
            .and_then(|diff| i16::try_from(diff).ok())
            .filter(|diff| (-1000..=1000).contains(diff))
    }

    pub fn berserked(&self) -> bool {
        self.berserked
    }
}

#[cfg(test)]
mod tests {
    use mongodb::bson::{self, Binary, spec::BinarySubtype};

    use super::*;

    #[test]
    fn test_huffman_moves_in_variant_game() {
        let issues = |variant: LilaVariant, start: &str, last_move: &str| {
            let raw: RawGame = bson::deserialize_from_document(doc! {
                "_id": "abcdefgh",
                "ca": DateTime::parse_rfc3339_str(start).unwrap(),
                "ua": DateTime::parse_rfc3339_str(last_move).unwrap(),
                "s": 35,
                "t": 0,
                "v": variant as i32,
                "hp": Binary { subtype: BinarySubtype::Generic, bytes: vec![] },
            })
            .unwrap();
            let mut issues = Vec::new();
            raw.moves(&mut issues).map(|_| issues)
        };

        // https://lichess.org/0qmiBs6n
        let (start, last_move) = ("2022-12-23T07:00:29.673Z", "2022-12-23T07:02:38.456Z");
        assert_eq!(
            issues(LilaVariant::Antichess, start, last_move).unwrap(),
            [Issue::VariantWrong]
        );
        assert_eq!(issues(LilaVariant::Standard, start, last_move).unwrap(), []);
        assert!(issues(LilaVariant::Atomic, start, last_move).is_err());

        // Ongoing during the incident
        assert_eq!(
            issues(
                LilaVariant::Antichess,
                "2022-12-20T00:00:00Z",
                "2022-12-26T00:00:00Z"
            )
            .unwrap(),
            [Issue::VariantWrong]
        );

        // Finished before or started after
        assert!(
            issues(
                LilaVariant::Antichess,
                "2022-12-23T06:55:00Z",
                "2022-12-23T07:00:49Z"
            )
            .is_err()
        );
        assert!(
            issues(
                LilaVariant::Antichess,
                "2022-12-23T07:20:00Z",
                "2022-12-23T07:25:00Z"
            )
            .is_err()
        );
    }
}
