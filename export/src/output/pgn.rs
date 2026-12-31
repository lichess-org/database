use std::fmt::{Display, Write as _};

use anyhow::Context as _;
use shakmaty::{
    ByColor, Chess, Color, EnPassantMode, KnownOutcome, Position as _, Role,
    fen::Fen,
    san::{San, SanPlus},
    variant::{Variant, VariantPosition},
};

use crate::{
    input::{Analysis, Clock, Eval, LilaStatus, LilaVariant, Moves, RawGame, Speed},
    month::Month,
    output::{Opening, Openings, Termination},
    replay::ReplayMove as _,
};

#[derive(Debug, Copy, Clone)]
pub struct PgnPlayer<'a> {
    pub name: &'a str,
    pub title: Option<&'a str>,
}

pub fn append_pgn(
    pgn: &mut String,
    raw: &RawGame,
    players: ByColor<PgnPlayer<'_>>,
    openings: Option<&Openings>,
) -> anyhow::Result<()> {
    let (sans, opening) = sans_and_opening(raw, openings)?;
    let result = match raw.status {
        LilaStatus::Created | LilaStatus::Started | LilaStatus::Aborted => "*",
        _ => KnownOutcome::from_winner(raw.winner()).as_str(),
    };
    append_tags(
        pgn,
        raw,
        players,
        openings.is_some().then_some(opening),
        result,
    );
    pgn.push('\n');
    append_movetext(pgn, raw, &sans)?;
    pgn.push(' ');
    pgn.push_str(result);
    pgn.push_str("\n\n");
    Ok(())
}

fn sans_and_opening<'a>(
    raw: &RawGame,
    openings: Option<&'a Openings>,
) -> anyhow::Result<(Vec<SanPlus>, Option<&'a Opening>)> {
    let mut opening = None;
    let mut pos = Chess::default();
    let sans = match raw.moves(&mut Vec::new())? {
        Moves::Huffman(moves) => moves
            .into_iter()
            .enumerate()
            .map(|(ply, m)| {
                let san = SanPlus::from_move_and_play_unchecked(&mut pos, m);
                if ply < Openings::MAX_PLIES
                    && let Some(openings) = openings
                {
                    opening = openings.get(&pos).or(opening);
                }
                san
            })
            .collect(),
        Moves::Sans(sans) => {
            if raw.variant == LilaVariant::Standard
                && let Some(openings) = openings
            {
                let mut pos = VariantPosition::from(pos);
                for san in sans.iter().take(Openings::MAX_PLIES) {
                    let Some(m) = san.resolve(&pos) else {
                        opening = None;
                        break;
                    };
                    pos.play_unchecked(m);
                    if let VariantPosition::Chess(pos) = &pos {
                        opening = openings.get(pos).or(opening);
                    }
                }
            }
            sans
        }
    };
    Ok((sans, opening))
}

fn append_tags(
    pgn: &mut String,
    raw: &RawGame,
    players: ByColor<PgnPlayer<'_>>,
    opening: Option<Option<&Opening>>,
    result: &str,
) {
    let mut tag = |name: &str, value: &dyn Display| {
        writeln!(pgn, "[{name} \"{value}\"]").expect("write to string");
    };
    let ratings = ByColor::new_with(|color| {
        raw.player(color)
            .rating()
            .map_or_else(|| "?".to_owned(), |rating| rating.to_string())
    });
    let start = raw.start.to_jiff();
    let date = start.strftime("%Y.%m.%d").to_string();

    tag("Event", &event(raw));
    tag("Site", &format_args!("https://lichess.org/game/{}", raw.id));
    tag("Date", &date);
    tag("Round", &"-");
    tag("White", &players.white.name);
    tag("Black", &players.black.name);
    tag("Result", &result);
    tag("UTCDate", &date);
    tag("UTCTime", &start.strftime("%H:%M:%S"));
    tag("WhiteElo", &ratings.white);
    tag("BlackElo", &ratings.black);
    if let Some(diff) = raw.player(Color::White).rating_diff() {
        tag("WhiteRatingDiff", &format_args!("{diff:+}"));
    }
    if let Some(diff) = raw.player(Color::Black).rating_diff() {
        tag("BlackRatingDiff", &format_args!("{diff:+}"));
    }
    if let Some(title) = players.white.title {
        tag("WhiteTitle", &title);
    }
    if let Some(title) = players.black.title {
        tag("BlackTitle", &title);
    }
    if raw.variant == LilaVariant::Standard
        && let Some(opening) = opening
    {
        tag("ECO", &opening.map_or("?", |opening| &opening.eco));
        tag("Opening", &opening.map_or("?", |opening| &opening.name));
    }
    match raw.clock {
        Some(Clock {
            limit_seconds,
            increment_seconds,
        }) => tag(
            "TimeControl",
            &format_args!("{limit_seconds}+{increment_seconds}"),
        ),
        None => tag("TimeControl", &"-"),
    }
    tag("Termination", &termination(raw.status));
    if matches!(
        raw.variant,
        LilaVariant::Chess960 | LilaVariant::Horde | LilaVariant::RacingKings
    ) {
        let fen = raw.initial_fen.clone().unwrap_or_else(|| {
            let pos = VariantPosition::new(raw.variant.into());
            Fen::from_position(&pos, EnPassantMode::Legal)
        });
        tag("FEN", &fen);
        tag("SetUp", &"1");
    }
    if raw.variant != LilaVariant::Standard {
        tag("Variant", &variant_name(raw.variant));
    }
}

fn event(raw: &RawGame) -> String {
    let perf = if raw.variant == LilaVariant::Standard {
        match raw.clock.map_or(Speed::Correspondence, Clock::speed) {
            Speed::UltraBullet => "UltraBullet",
            Speed::Bullet => "Bullet",
            Speed::Blitz => "Blitz",
            Speed::Rapid => "Rapid",
            Speed::Classical => "Classical",
            Speed::Correspondence => "Correspondence",
        }
    } else {
        variant_name(raw.variant)
    };
    if let Some(id) = &raw.arena_id {
        format!("Rated {perf} tournament https://lichess.org/tournament/{id}")
    } else if let Some(id) = &raw.swiss_id {
        format!("{perf} swiss https://lichess.org/swiss/{id}")
    } else {
        format!("Rated {perf} game")
    }
}

fn variant_name(variant: LilaVariant) -> &'static str {
    match variant {
        LilaVariant::Standard => "Standard",
        LilaVariant::Chess960 => "Chess960",
        LilaVariant::FromPosition => "From Position",
        LilaVariant::KingOfTheHill => "King of the Hill",
        LilaVariant::ThreeCheck => "Three-check",
        LilaVariant::Antichess => "Antichess",
        LilaVariant::Atomic => "Atomic",
        LilaVariant::Horde => "Horde",
        LilaVariant::RacingKings => "Racing Kings",
        LilaVariant::Crazyhouse => "Crazyhouse",
    }
}

fn termination(status: LilaStatus) -> &'static str {
    match status {
        LilaStatus::Created | LilaStatus::Started => "Unterminated",
        _ => Termination::from_status(status)
            .unwrap_or(Termination::Abandoned)
            .as_str(),
    }
}

fn append_movetext(pgn: &mut String, raw: &RawGame, sans: &[SanPlus]) -> anyhow::Result<()> {
    let clock_history = raw.clock_history()?;
    let draw_offers = raw.draw_offers.normalized_plies(raw.start_ply, raw.ply);
    let start_ply = usize::from(raw.start_ply.0);
    // For reproducible exports, as in the parquet files
    let cutoff = Month::from_date_time(raw.start)
        .and_then(Month::cutoff)
        .context("start out of range")?;
    let analysis = raw
        .analysis
        .as_ref()
        .filter(|analysis| raw.analysed && analysis.date < cutoff);

    let initial_eval = match analysis {
        Some(_) => legacy_initial_eval(raw)?,
        None => Eval::default(),
    };

    let mut force_move_number = true;
    for (index, san) in sans.iter().enumerate() {
        let ply = start_ply + index;
        let turn = Color::from_white(ply.is_multiple_of(2));
        let clock = clock_history
            .as_ref()
            .and_then(|history| history.get(turn).get(index / 2));
        let (eval, glyph) = analysis
            .and_then(|analysis| annotation(analysis, initial_eval, turn, ply))
            .unwrap_or_default();
        let draw_offer = draw_offers
            .iter()
            .any(|offer| usize::from(offer.0) == index);

        if index > 0 {
            pgn.push(' ');
        }
        if turn.is_white() {
            write!(pgn, "{}. ", ply / 2 + 1)?;
        } else if force_move_number {
            write!(pgn, "{}... ", ply / 2 + 1)?;
        }
        if matches!(
            san.san,
            San::Put {
                role: Role::Pawn,
                ..
            }
        ) {
            pgn.push('P');
        }
        san.append_to_string(pgn);
        pgn.push_str(glyph);

        if draw_offer {
            write!(pgn, " {{ {} offers draw }}", turn.fold_wb("White", "Black"))?;
        }
        let eval = match eval {
            Eval { cp: Some(cp), .. } => Some(format!("[%eval {:?}]", cp as f32 / 100.0)),
            Eval {
                mate: Some(mate), ..
            } => Some(format!("[%eval #{mate}]")),
            _ => None,
        };
        let clock = clock.map(|clock| {
            let seconds = clock.round_seconds().max(0);
            format!(
                "[%clk {}:{:02}:{:02}]",
                seconds / 3600,
                seconds / 60 % 60,
                seconds % 60
            )
        });
        match (&eval, &clock) {
            (Some(eval), Some(clock)) => write!(pgn, " {{ {eval} {clock} }}")?,
            (Some(comment), None) | (None, Some(comment)) => write!(pgn, " {{ {comment} }}")?,
            (None, None) => (),
        }
        force_move_number = draw_offer || eval.is_some() || clock.is_some();
    }
    Ok(())
}

// Assumed by lila when missing in old analyses
const LEGACY_CHESS_EVAL: Eval = Eval {
    cp: Some(15),
    mate: None,
};

fn legacy_initial_eval(raw: &RawGame) -> anyhow::Result<Eval> {
    let is_starting_position = Variant::from(raw.variant) == Variant::Chess
        && Fen::from_position(&raw.initial_position()?, EnPassantMode::Legal) == Fen::default();
    Ok(if is_starting_position {
        LEGACY_CHESS_EVAL
    } else {
        Eval::default()
    })
}

fn annotation(
    analysis: &Analysis,
    initial_eval: Eval,
    turn: Color,
    ply: usize,
) -> Option<(Eval, &'static str)> {
    let (before, after, has_variation) = analysis.move_evals(ply)?;
    let before = if ply == 0 && before == Eval::default() {
        initial_eval
    } else {
        before
    };
    let glyph = has_variation.then(|| glyph(turn, before, after)).flatten();
    Some((after, glyph.unwrap_or_default()))
}

const INACCURACY: &str = "?!";
const MISTAKE: &str = "?";
const BLUNDER: &str = "??";

fn glyph(turn: Color, before: Eval, after: Eval) -> Option<&'static str> {
    let sign = turn.fold_wb(1, -1);
    let cp = |eval: Eval| eval.cp.map(|cp| sign * cp);
    let mate = |eval: Eval| eval.mate.map(|mate| sign * i32::from(mate));

    if let (Some(before), Some(after)) = (cp(before), cp(after)) {
        return match before.clamp(-1000, 1000) - after.clamp(-1000, 1000) {
            300.. => Some(BLUNDER),
            100.. => Some(MISTAKE),
            50.. => Some(INACCURACY),
            _ => None,
        };
    }

    // How decided the game was anyway, without the mate
    let severity = |cp: i32| match cp {
        1000.. => INACCURACY,
        701.. => MISTAKE,
        _ => BLUNDER,
    };
    match (mate(before), mate(after)) {
        // Mate created
        (None, Some(mate)) if mate < 0 => Some(severity(-cp(before).unwrap_or(0))),
        // Mate lost
        (Some(mate), None) if mate > 0 => Some(severity(cp(after).unwrap_or(0))),
        (Some(before), Some(after)) if before > 0 && after < 0 => Some(BLUNDER),
        // Mate delayed
        (Some(before), Some(after)) if (1..=5).contains(&before) && after >= before => {
            Some(INACCURACY)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use mongodb::bson::{self, Binary, DateTime, doc, spec::BinarySubtype};

    use super::*;
    use crate::{
        input::RawAnalysis,
        testing::{fixture_path, fixtures},
    };

    #[test]
    fn test_like_pgn_exports() {
        let openings = Openings::read(&[fixture_path("openings.tsv")]).unwrap();
        for (id, raw, parsed) in fixtures() {
            let player = |name: &str, title: &str| PgnPlayer {
                name: parsed.tag(name).unwrap(),
                title: parsed.tag(title),
            };
            let players = ByColor {
                white: player("White", "WhiteTitle"),
                black: player("Black", "BlackTitle"),
            };
            let mut pgn = String::new();
            append_pgn(&mut pgn, &raw, players, Some(&openings)).unwrap();

            let mut expected =
                fs::read_to_string(fixture_path(&format!("games/{id}.pgn"))).unwrap();
            if parsed.tag("Date").is_none() {
                // Original export predates some changes to the format
                pgn = pgn
                    .replace("https://lichess.org/game/", "https://lichess.org/")
                    .lines()
                    .filter(|line| !line.starts_with("[Date ") && !line.starts_with("[Round "))
                    .map(without_black_move_numbers)
                    .collect::<Vec<_>>()
                    .join("\n");
                expected = expected
                    .lines()
                    .map(without_black_move_numbers)
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            assert_eq!(pgn.trim_end(), expected.trim_end(), "{id}");

            let mut without_openings = String::new();
            append_pgn(&mut without_openings, &raw, players, None).unwrap();
            assert!(!without_openings.contains("[ECO "));
            assert!(!without_openings.contains("[Opening "));
        }
    }

    fn without_black_move_numbers(line: &str) -> String {
        line.split(' ')
            .filter(|token| !token.ends_with("..."))
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn test_legacy_initial_eval() {
        let first_move = |variant: i32, fen: Option<&str>, init: Option<&str>| {
            let analysis: RawAnalysis = bson::deserialize_from_document(doc! {
                "_id": "abcdefgh",
                "date": DateTime::from_millis(0),
                "init": init,
                "data": "-40,,e4",
            })
            .unwrap();
            let mut raw: RawGame = bson::deserialize_from_document(doc! {
                "_id": "abcdefgh",
                "ca": DateTime::from_millis(0),
                "s": 31,
                "t": 1,
                "v": variant,
                "if": fen,
                "an": true,
                // a3
                "pg": Binary { subtype: BinarySubtype::Generic, bytes: vec![2] },
            })
            .unwrap();
            raw.analysis = Some(analysis.parse().unwrap());
            let Moves::Sans(sans) = raw.moves(&mut Vec::new()).unwrap() else {
                panic!("expected sans");
            };
            let mut movetext = String::new();
            append_movetext(&mut movetext, &raw, &sans).unwrap();
            movetext
        };
        let judged = "1. a3?! { [%eval -0.4] }";
        let not_judged = "1. a3 { [%eval -0.4] }";
        assert_eq!(first_move(1, None, None), judged);
        assert_eq!(first_move(1, None, Some("0")), not_judged);
        assert_eq!(first_move(2, None, None), judged);
        let chess960 = "bbnrkrqn/pppppppp/8/8/8/8/PPPPPPPP/BBNRKRQN w KQkq - 0 1";
        assert_eq!(first_move(2, Some(chess960), None), not_judged);
        assert_eq!(first_move(2, Some(chess960), Some("15")), judged);
        for variant in [4, 5, 6, 7, 10] {
            assert_eq!(first_move(variant, None, None), not_judged);
        }
    }

    #[test]
    fn test_glyph() {
        let cp = |cp| Eval {
            cp: Some(cp),
            mate: None,
        };
        let mate = |mate| Eval {
            cp: None,
            mate: Some(mate),
        };
        for (before, after, expected) in [
            (cp(0), cp(-49), None),
            (cp(0), cp(-50), Some("?!")),
            (cp(0), cp(-100), Some("?")),
            (cp(0), cp(-300), Some("??")),
            (cp(0), cp(300), None),
            (cp(2000), cp(1000), None),
            (cp(0), mate(-3), Some("??")),
            (cp(-701), mate(-3), Some("?")),
            (cp(-1000), mate(-3), Some("?!")),
            (cp(0), mate(3), None),
            (mate(3), cp(0), Some("??")),
            (mate(3), cp(701), Some("?")),
            (mate(3), cp(1000), Some("?!")),
            (mate(3), mate(-3), Some("??")),
            (mate(3), mate(2), None),
            (mate(5), mate(5), Some("?!")),
            (mate(6), mate(7), None),
            (mate(-3), mate(-1), None),
        ] {
            let flip = |eval: Eval| Eval {
                cp: eval.cp.map(|cp| -cp),
                mate: eval.mate.map(|mate| -mate),
            };
            assert_eq!(glyph(Color::White, before, after), expected);
            assert_eq!(glyph(Color::Black, flip(before), flip(after)), expected);
        }
    }
}
