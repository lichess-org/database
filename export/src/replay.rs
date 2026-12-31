use shakmaty::{
    KnownOutcome, Move, Outcome, Position, Rank, Role,
    packed::PackedMoves,
    san::{San, SanPlus},
    variant::VariantPosition,
};

use crate::output::Issue;

pub struct Replayed {
    pub moves: PackedMoves,
    pub issues: Vec<Issue>,
    pub won_or_lost: bool,
}

pub trait ReplayMove {
    fn resolve(&self, pos: &VariantPosition) -> Option<Move>;
}

impl ReplayMove for San {
    fn resolve(&self, pos: &VariantPosition) -> Option<Move> {
        resolve(pos, *self)
    }
}

impl ReplayMove for SanPlus {
    fn resolve(&self, pos: &VariantPosition) -> Option<Move> {
        self.san.resolve(pos)
    }
}

impl ReplayMove for Move {
    fn resolve(&self, pos: &VariantPosition) -> Option<Move> {
        // Decoding implies legality, but only in standard chess. See
        // Issue::VariantWrong.
        (matches!(pos, VariantPosition::Chess(_)) || pos.is_legal(*self)).then_some(*self)
    }
}

pub fn replay<M: ReplayMove>(
    mut pos: VariantPosition,
    moves: &[M],
    plies: u16,
    result: KnownOutcome,
) -> Replayed {
    let mut encoder = PackedMoves::encoder_with_capacity(moves.len());
    let mut issues = Vec::new();
    let mut complete = moves.len() == usize::from(plies);
    if moves.len() < usize::from(plies) {
        issues.push(Issue::MissingMoves);
    }
    for m in moves {
        if pos.is_insufficient_material() {
            push_once(&mut issues, Issue::MovesAfterEnd);
        }
        let Some(m) = m.resolve(&pos) else {
            let issue = if pos.is_variant_end() || pos.legal_moves().is_empty() {
                Issue::MovesAfterEnd
            } else {
                Issue::IllegalMove
            };
            push_once(&mut issues, issue);
            complete = false;
            break;
        };
        encoder.encode_next(&pos, m);
        pos.play_unchecked(m);
    }
    let outcome = pos.outcome();
    if issues.is_empty() {
        match outcome {
            Outcome::Known(outcome) if pos.is_variant_end() || pos.legal_moves().is_empty() => {
                if outcome != result {
                    issues.push(Issue::ResultWrong);
                }
            }
            Outcome::Known(KnownOutcome::Draw) if result != KnownOutcome::Draw => {
                issues.push(Issue::ResultWrong);
            }
            _ => (),
        }
    }
    Replayed {
        moves: encoder.finish(),
        issues,
        won_or_lost: complete && matches!(outcome, Outcome::Known(KnownOutcome::Decisive { .. })),
    }
}

fn push_once(issues: &mut Vec<Issue>, issue: Issue) {
    if !issues.contains(&issue) {
        issues.push(issue);
    }
}

fn resolve(pos: &VariantPosition, san: San) -> Option<Move> {
    match san {
        San::Normal {
            role,
            file,
            rank,
            to,
            promotion,
            ..
        } => {
            let promotion = promotion.or_else(|| {
                (role == Role::Pawn && to.rank() == pos.turn().relative_rank(Rank::Eighth))
                    .then_some(Role::Queen)
            });
            pos.san_candidates(role, to)
                .into_iter()
                .filter(|m| {
                    m.from().is_some_and(|from| {
                        file.is_none_or(|f| f == from.file())
                            && rank.is_none_or(|r| r == from.rank())
                    }) && m.promotion() == promotion
                })
                .min_by_key(|m| m.from())
        }
        San::Castle(side) => pos.castling_moves(side).first().copied(),
        San::Put { role, to } => pos
            .san_candidates(role, to)
            .into_iter()
            .find(|m| matches!(m, Move::Put { .. })),
        San::Null => None,
    }
}

#[cfg(test)]
mod tests {
    use shakmaty::{Color, variant::Variant};

    use super::*;

    fn sans(sans: &[&str]) -> Vec<San> {
        sans.iter().map(|san| san.parse().unwrap()).collect()
    }

    fn issues(variant: Variant, moves: &[&str], result: KnownOutcome) -> Vec<Issue> {
        replay_all(VariantPosition::new(variant), &sans(moves), result).issues
    }

    fn replay_all(pos: VariantPosition, moves: &[San], result: KnownOutcome) -> Replayed {
        replay(pos, moves, moves.len() as u16, result)
    }

    const WHITE: KnownOutcome = KnownOutcome::Decisive {
        winner: Color::White,
    };
    const BLACK: KnownOutcome = KnownOutcome::Decisive {
        winner: Color::Black,
    };

    #[test]
    fn test_issues() {
        let mate = ["f3", "e5", "g4", "Qh4#"];
        assert_eq!(issues(Variant::Chess, &mate, BLACK), []);
        assert_eq!(issues(Variant::Chess, &mate, WHITE), [Issue::ResultWrong]);
        assert_eq!(
            issues(Variant::Chess, &["f3", "e5", "g4", "Qh4#", "a3"], BLACK),
            [Issue::MovesAfterEnd]
        );
        assert_eq!(
            issues(Variant::Chess, &["e4", "e5", "Ke3"], WHITE),
            [Issue::IllegalMove]
        );
        assert_eq!(
            issues(Variant::Chess, &["e4", "e5", "Nf3", "O-O"], WHITE),
            [Issue::IllegalMove]
        );
        assert_eq!(issues(Variant::Chess, &["e4", "e5"], WHITE), []);
    }

    #[test]
    fn test_won_or_lost() {
        let won_or_lost = |variant: Variant, moves: &[&str]| {
            replay_all(VariantPosition::new(variant), &sans(moves), WHITE).won_or_lost
        };
        assert!(won_or_lost(Variant::Chess, &["f3", "e5", "g4", "Qh4#"]));
        assert!(won_or_lost(
            Variant::KingOfTheHill,
            &[
                "e4", "e5", "Ke2", "a6", "Ke3", "a5", "Kf3", "a4", "Kg4", "a3", "Kf5", "axb2",
                "Kxe5"
            ]
        ));
        assert!(!won_or_lost(Variant::Chess, &["f3", "e5", "g4"]));
        assert!(!won_or_lost(
            Variant::Chess,
            &["f3", "e5", "g4", "Qh4#", "a3"]
        ));
        assert!(!won_or_lost(
            Variant::Chess,
            &[
                "e3", "a5", "Qh5", "Ra6", "Qxa5", "h5", "h4", "Rah6", "Qxc7", "f6", "Qxd7+", "Kf7",
                "Qxb7", "Qd3", "Qxb8", "Qh7", "Qxc8", "Kg6", "Qe6"
            ]
        ));
        assert!(
            !replay(
                VariantPosition::new(Variant::Chess),
                &sans(&["f3", "e5", "g4", "Qh4#"]),
                5,
                BLACK
            )
            .won_or_lost
        );
    }

    #[test]
    fn test_missing_moves() {
        let replay = |moves: &[&str]| {
            super::replay(VariantPosition::new(Variant::Chess), &sans(moves), 4, WHITE)
        };
        assert_eq!(replay(&["e4", "e5", "Nf3", "Nc6"]).issues, []);
        assert_eq!(replay(&["e4", "e5", "Nf3"]).issues, [Issue::MissingMoves]);
        let gap = replay(&["e4", "e5", "Nc6"]);
        assert_eq!(gap.issues, [Issue::MissingMoves, Issue::IllegalMove]);
        assert_eq!(gap.moves, replay(&["e4", "e5"]).moves);
    }

    #[test]
    fn test_antichess_continued_as_standard() {
        // https://lichess.org/0qmiBs6n
        let sans = sans(&[
            "e4", "c5", "Qh5", "d5", "Qxh7", "Rxh7", "exd5", "Qxd5", "Bc4", "Qxd2+", "Kf1",
            "Qxc1+", "Ke2",
        ]);
        let mut pos = VariantPosition::new(Variant::Chess);
        let moves: Vec<Move> = sans
            .iter()
            .map(|san| {
                let m = san.to_move(&pos).unwrap();
                pos.play_unchecked(m);
                m
            })
            .collect();
        let replay = |variant: Variant| {
            super::replay(
                VariantPosition::new(variant),
                &moves,
                moves.len() as u16,
                WHITE,
            )
        };
        assert_eq!(replay(Variant::Chess).issues, []);
        let antichess = replay(Variant::Antichess);
        assert_eq!(antichess.issues, [Issue::IllegalMove]);
        assert_eq!(
            antichess.moves,
            replay_all(VariantPosition::new(Variant::Antichess), &sans[..10], WHITE).moves
        );
    }

    #[test]
    fn test_moves_after_insufficient_material() {
        let start = VariantPosition::from_setup(
            Variant::Chess,
            "k7/8/8/8/8/8/8/K6N w - - 0 1"
                .parse::<shakmaty::fen::Fen>()
                .unwrap()
                .into_setup(),
            shakmaty::CastlingMode::Standard,
        )
        .unwrap();
        let moves = sans(&["Ng3", "Kb8", "Nf5"]);
        let replayed = replay_all(start.clone(), &moves, KnownOutcome::Draw);
        assert_eq!(replayed.issues, [Issue::MovesAfterEnd]);

        let mut pos = start;
        let mut encoder = PackedMoves::encoder_with_capacity(moves.len());
        for san in moves {
            let m = san.to_move(&pos).unwrap();
            encoder.encode_next(&pos, m);
            pos.play_unchecked(m);
        }
        assert_eq!(replayed.moves, encoder.finish());
    }

    #[test]
    fn test_lenient_like_scalachess() {
        let pos = VariantPosition::new(Variant::Chess);
        assert_eq!(
            replay_all(pos.clone(), &sans(&["e4", "d5", "d5"]), WHITE).issues,
            []
        );
        assert_eq!(
            replay_all(
                pos,
                &sans(&["e4", "e5", "Nc3", "Nc6", "Ne2", "Nf6", "g3", "Ng4", "Ng1"]),
                WHITE
            )
            .issues,
            []
        );
    }
}
