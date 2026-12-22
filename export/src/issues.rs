use mongodb::bson::DateTime;
use shakmaty::{Bitboard, ByColor, Color};

use crate::{
    input::{Analysis, Centis, Eval, LilaStatus, LilaVariant, RawGame, UserId},
    output::Issue,
};

pub fn detect(
    raw: &RawGame,
    plies: u16,
    user_ids: ByColor<&UserId>,
    clock_history: Option<&ByColor<Vec<Centis>>>,
    analysis: Option<(&Analysis, &[Eval])>,
    replay_issues: Vec<Issue>,
) -> Vec<Issue> {
    let mut issues = replay_issues;
    if user_ids.white == user_ids.black {
        issues.push(Issue::SelfPlay);
    }
    if result_suspect(raw, plies, clock_history) {
        issues.push(Issue::ResultSuspect);
    }
    if fen_castling_wrong(raw) {
        issues.push(Issue::FenCastlingWrong);
    }
    if rating_suspect(raw) {
        issues.push(Issue::RatingSuspect);
    }
    if let Some((analysis, evals)) = analysis {
        if eval_wrong(evals) {
            issues.push(Issue::EvalWrong);
        }
        if eval_suspect(raw.variant, analysis.date) {
            issues.push(Issue::EvalSuspect);
        }
    }
    issues.sort_unstable();
    issues
}

fn eval_wrong(evals: &[Eval]) -> bool {
    let evals = evals.get(1..).unwrap_or_default();
    let mut mates: Vec<u16> = evals
        .iter()
        .filter_map(|eval| eval.mate)
        .map(i16::unsigned_abs)
        .filter(|&mate| mate > 0)
        .collect();
    mates.sort_unstable();
    evals.len() >= 10
        && mates
            .chunk_by(|a, b| a == b)
            .any(|same| same.len() * 10 >= evals.len() * 8)
}

fn eval_suspect(variant: LilaVariant, date: DateTime) -> bool {
    let utc = |year, month, day, hour, minute| {
        DateTime::builder()
            .year(year)
            .month(month)
            .day(day)
            .hour(hour)
            .minute(minute)
            .build()
            .expect("valid engine incident time")
    };
    let opening_evals = utc(2020, 7, 31, 11, 1) <= date && date < utc(2020, 8, 15, 12, 58);
    let nnue = utc(2020, 11, 29, 0, 0) <= date && date < utc(2020, 12, 28, 0, 0);
    match variant {
        LilaVariant::Standard | LilaVariant::FromPosition => false,
        LilaVariant::Chess960 => opening_evals,
        _ => opening_evals || nnue,
    }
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

fn result_suspect(raw: &RawGame, plies: u16, clock_history: Option<&ByColor<Vec<Centis>>>) -> bool {
    if !matches!(
        raw.status,
        LilaStatus::Timeout | LilaStatus::OutOfTime | LilaStatus::NoStart
    ) {
        return false;
    }
    let Some(clock) = raw.clock else {
        return false;
    };
    let max_remaining_millis = (i64::from(clock.limit_seconds)
        + i64::from(clock.increment_seconds) * i64::from(plies))
        * 1000;
    outages().into_iter().any(|(from, until)| {
        raw.start < until
            && raw.last_move < until
            && (raw.last_move >= from
                || (raw.last_move.timestamp_millis() + max_remaining_millis
                    >= from.timestamp_millis()
                    && raw.last_move.timestamp_millis()
                        + clock_history
                            .and_then(|history| final_turn_millis(raw, plies, history))
                            .unwrap_or(max_remaining_millis)
                        >= from.timestamp_millis()))
    })
}

fn final_turn_millis(raw: &RawGame, plies: u16, history: &ByColor<Vec<Centis>>) -> Option<i64> {
    let turn = Color::from_white(raw.ply.0.is_multiple_of(2));
    let moves = usize::from(plies / 2);
    let side = history.get(turn);
    let before = side.get(moves.checked_sub(1)?)?;
    let after = side.get(moves).copied().unwrap_or(Centis(0));
    Some(i64::from(before.0 - after.0).max(0) * 10)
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

    fn result_suspect_without_history(raw: &RawGame) -> bool {
        result_suspect(raw, raw.plies().unwrap(), None)
    }

    #[test]
    fn test_result_suspect() {
        assert!(result_suspect_without_history(&raw_game(doc! {})));
        assert!(result_suspect_without_history(&raw_game(doc! { "s": 33 })));
        assert!(!result_suspect_without_history(&raw_game(doc! { "s": 31 })));
        assert!(!result_suspect_without_history(&raw_game(doc! {
            "ua": DateTime::parse_rfc3339_str("2021-03-12T07:08:00Z").unwrap(),
        })));
        assert!(!result_suspect_without_history(&raw_game(doc! {
            "ca": DateTime::parse_rfc3339_str("2021-03-12T06:00:00Z").unwrap(),
            "ua": DateTime::parse_rfc3339_str("2021-03-12T06:10:00Z").unwrap(),
        })));
        assert!(result_suspect_without_history(&raw_game(doc! {
            "ca": DateTime::parse_rfc3339_str("2021-03-08T06:50:00Z").unwrap(),
            "ua": DateTime::parse_rfc3339_str("2021-03-08T06:52:00Z").unwrap(),
        })));
    }

    #[test]
    fn test_result_suspect_from_clock_history() {
        let raw = raw_game(doc! {
            "ua": DateTime::parse_rfc3339_str("2021-03-12T07:00:00Z").unwrap(),
        });
        let history = |before: i32, after: Option<i32>| {
            let mut white = vec![Centis(10000); 19];
            white.push(Centis(before));
            white.extend(after.map(Centis));
            ByColor {
                white,
                black: vec![Centis(10000); 20],
            }
        };
        assert!(result_suspect(&raw, raw.plies().unwrap(), None));
        assert!(result_suspect(
            &raw,
            raw.plies().unwrap(),
            Some(&history(12000, Some(0)))
        ));
        assert!(result_suspect(
            &raw,
            raw.plies().unwrap(),
            Some(&history(12000, None))
        ));
        assert!(!result_suspect(
            &raw,
            raw.plies().unwrap(),
            Some(&history(11999, Some(0)))
        ));
        assert!(!result_suspect(
            &raw,
            raw.plies().unwrap(),
            Some(&history(12000, Some(3000)))
        ));
        assert!(result_suspect(
            &raw,
            raw.plies().unwrap(),
            Some(&history(15000, Some(3000)))
        ));
        assert!(result_suspect(
            &raw,
            raw.plies().unwrap(),
            Some(&ByColor::new_with(|_| Vec::new()))
        ));
    }

    #[test]
    fn test_eval_wrong() {
        let mates = |mates: &[Option<i16>]| -> Vec<Eval> {
            std::iter::once(Eval::default())
                .chain(mates.iter().map(|&mate| Eval {
                    cp: mate.is_none().then_some(20),
                    mate,
                }))
                .collect()
        };
        let stuck: Vec<Option<i16>> = [5, -5].iter().cycle().take(8).map(|&m| Some(m)).collect();
        let mut evals = stuck.clone();
        evals.extend([None, None]);
        assert!(eval_wrong(&mates(&evals)));
        evals.push(None);
        assert!(!eval_wrong(&mates(&evals)));
        assert!(!eval_wrong(&mates(&stuck)));
        let forced: Vec<Option<i16>> = (1..=10).rev().map(Some).collect();
        assert!(!eval_wrong(&mates(&forced)));
        assert!(!eval_wrong(&mates(&[Some(0); 10])));
    }

    #[test]
    fn test_eval_suspect() {
        let date = |s: &str| DateTime::parse_rfc3339_str(s).unwrap();
        assert!(!eval_suspect(
            LilaVariant::Atomic,
            date("2020-07-31T11:00:59.999Z")
        ));
        assert!(eval_suspect(
            LilaVariant::Atomic,
            date("2020-07-31T11:01:00Z")
        ));
        assert!(eval_suspect(
            LilaVariant::Chess960,
            date("2020-08-15T12:57:59Z")
        ));
        assert!(!eval_suspect(
            LilaVariant::Atomic,
            date("2020-08-15T12:58:00Z")
        ));
        assert!(!eval_suspect(
            LilaVariant::Standard,
            date("2020-08-01T00:00:00Z")
        ));
        assert!(!eval_suspect(
            LilaVariant::Horde,
            date("2020-11-28T23:59:59Z")
        ));
        assert!(eval_suspect(
            LilaVariant::Horde,
            date("2020-11-29T00:00:00Z")
        ));
        assert!(eval_suspect(
            LilaVariant::Crazyhouse,
            date("2020-12-27T23:59:59Z")
        ));
        assert!(!eval_suspect(
            LilaVariant::Crazyhouse,
            date("2020-12-28T00:00:00Z")
        ));
        assert!(!eval_suspect(
            LilaVariant::Chess960,
            date("2020-12-10T00:00:00Z")
        ));
        assert!(!eval_suspect(
            LilaVariant::Standard,
            date("2020-12-10T00:00:00Z")
        ));
    }
}
