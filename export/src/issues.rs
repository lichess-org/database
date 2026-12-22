use mongodb::bson::DateTime;
use shakmaty::{Bitboard, ByColor};

use crate::{
    input::{LilaStatus, LilaVariant, RawGame, UserId},
    output::Issue,
};

pub fn detect(raw: &RawGame, user_ids: ByColor<&UserId>) -> Vec<Issue> {
    let mut issues = Vec::new();
    issues.extend(replay_issues(raw));
    if user_ids.white == user_ids.black {
        issues.push(Issue::SelfPlay);
    }
    if result_suspect(raw) {
        issues.push(Issue::ResultSuspect);
    }
    if fen_castling_wrong(raw) {
        issues.push(Issue::FenCastlingWrong);
    }
    if rating_suspect(raw) {
        issues.push(Issue::RatingSuspect);
    }
    if raw.analysed {
        issues.extend(eval_issues(raw));
    }
    issues
}

fn replay_issues(_raw: &RawGame) -> Vec<Issue> {
    todo!("illegal_move, moves_after_end, result_wrong")
}

fn eval_issues(_raw: &RawGame) -> Vec<Issue> {
    todo!("eval_wrong, eval_suspect")
}

fn fen_castling_wrong(raw: &RawGame) -> bool {
    raw.variant == LilaVariant::Chess960
        && raw.initial_fen.as_ref().is_some_and(|fen| {
            let setup = fen.as_setup();
            setup.castling_rights != setup.board.rooks() & Bitboard::BACKRANKS
        })
}

fn rating_suspect(raw: &RawGame) -> bool {
    let utc = |minute| {
        DateTime::builder()
            .year(2022)
            .month(12)
            .day(23)
            .hour(9)
            .minute(minute)
            .build()
            .expect("valid rating incident time")
    };
    utc(19) <= raw.start && raw.start < utc(25)
}

fn outages() -> [(DateTime, DateTime); 2] {
    let utc = |day, hour, minute| {
        DateTime::builder()
            .year(2021)
            .month(3)
            .day(day)
            .hour(hour)
            .minute(minute)
            .build()
            .expect("valid outage time")
    };
    [
        (utc(8, 6, 51), utc(8, 6, 56)),
        (utc(12, 7, 2), utc(12, 7, 7)),
    ]
}

fn result_suspect(raw: &RawGame) -> bool {
    if !matches!(
        raw.status,
        LilaStatus::Timeout | LilaStatus::OutOfTime | LilaStatus::NoStart
    ) {
        return false;
    }
    let Some(clock) = raw.clock else {
        return false;
    };
    let plies = i64::from(raw.ply.0.saturating_sub(raw.start_ply.0));
    let max_remaining_millis =
        (i64::from(clock.limit_seconds) + i64::from(clock.increment_seconds) * plies) * 1000;
    outages().into_iter().any(|(from, until)| {
        raw.start < until
            && raw.last_move < until
            && (raw.last_move >= from
                || (raw.last_move.timestamp_millis() + max_remaining_millis
                    >= from.timestamp_millis()
                    && todo!("end of the game from the clock history")))
    })
}

#[cfg(test)]
mod tests {
    use mongodb::bson::{self, Binary, Document, doc, spec::BinarySubtype};

    use super::*;

    fn raw_game(fields: Document) -> RawGame {
        let mut game = doc! {
            "_id": "abcdefgh",
            "ca": DateTime::parse_rfc3339_str("2021-03-12T06:50:00Z").unwrap(),
            "ua": DateTime::parse_rfc3339_str("2021-03-12T07:03:00Z").unwrap(),
            "s": 35,
            "t": 40,
            "c": Binary { subtype: BinarySubtype::Generic, bytes: vec![3, 2, 0, 0, 0, 0, 0, 0] },
        };
        game.extend(fields);
        bson::deserialize_from_document(game).unwrap()
    }

    #[test]
    fn test_fen_castling_wrong() {
        let fen = |fen: &str| raw_game(doc! { "v": 2, "if": fen });
        assert!(!fen_castling_wrong(&fen(
            "bbnrkrqn/pppppppp/8/8/8/8/PPPPPPPP/BBNRKRQN w KQkq - 0 1"
        )));
        assert!(!fen_castling_wrong(&fen(
            "bbnrkrqn/pppppppp/8/8/8/8/PPPPPPPP/BBNRKRQN w DFdf - 0 1"
        )));
        assert!(fen_castling_wrong(&fen(
            "bbnrkrqn/pppppppp/8/8/8/8/PPPPPPPP/BBNRKRQN w - - 0 1"
        )));
        assert!(fen_castling_wrong(&fen(
            "bbnrkrqn/pppppppp/8/8/8/8/PPPPPPPP/BBNRKRQN w Kkq - 0 1"
        )));
    }

    #[test]
    fn test_rating_suspect() {
        let created = |time: &str| {
            raw_game(doc! {
                "ca": DateTime::parse_rfc3339_str(time).unwrap(),
                "ua": DateTime::parse_rfc3339_str("2022-12-23T09:30:00Z").unwrap(),
            })
        };
        assert!(!rating_suspect(&created("2022-12-23T09:18:59.999Z")));
        assert!(rating_suspect(&created("2022-12-23T09:19:00Z")));
        assert!(rating_suspect(&created("2022-12-23T09:24:59.999Z")));
        assert!(!rating_suspect(&created("2022-12-23T09:25:00Z")));
    }

    #[test]
    fn test_result_suspect() {
        assert!(result_suspect(&raw_game(doc! {})));
        assert!(result_suspect(&raw_game(doc! { "s": 33 })));
        assert!(!result_suspect(&raw_game(doc! { "s": 31 })));
        assert!(!result_suspect(&raw_game(doc! {
            "ua": DateTime::parse_rfc3339_str("2021-03-12T07:08:00Z").unwrap(),
        })));
        assert!(!result_suspect(&raw_game(doc! {
            "ca": DateTime::parse_rfc3339_str("2021-03-12T06:00:00Z").unwrap(),
            "ua": DateTime::parse_rfc3339_str("2021-03-12T06:10:00Z").unwrap(),
        })));
        assert!(result_suspect(&raw_game(doc! {
            "ca": DateTime::parse_rfc3339_str("2021-03-08T06:50:00Z").unwrap(),
            "ua": DateTime::parse_rfc3339_str("2021-03-08T06:52:00Z").unwrap(),
        })));
    }
}
