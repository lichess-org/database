use std::{collections::HashMap, fs, path::PathBuf};

use anyhow::{Context as _, ensure};
use shakmaty::{Chess, EnPassantMode, Position, san::SanPlus, zobrist::Zobrist64};

const HEADER: &str = "eco\tname\tpgn";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opening {
    pub eco: String,
    pub name: String,
}

#[derive(Default)]
pub struct Openings {
    by_position: HashMap<Zobrist64, Opening>,
}

impl Openings {
    pub const MAX_PLIES: usize = 40;
    const MIN_PIECES: usize = 20;

    /// Reads files like those from https://github.com/lichess-org/chess-openings.
    pub fn read(paths: &[PathBuf]) -> anyhow::Result<Openings> {
        let mut openings = Openings::default();
        for path in paths {
            fs::read_to_string(path)
                .map_err(anyhow::Error::from)
                .and_then(|tsv| openings.add(&tsv))
                .with_context(|| format!("failed to read {}", path.display()))?;
        }
        Ok(openings)
    }

    fn add(&mut self, tsv: &str) -> anyhow::Result<()> {
        let mut lines = tsv.lines();
        ensure!(
            lines.next() == Some(HEADER),
            "expected header: eco, name, pgn"
        );
        let mut lines = lines.peekable();
        ensure!(lines.peek().is_some(), "no openings");
        for line in lines {
            let (key, opening) =
                parse_line(line).with_context(|| format!("invalid opening {line:?}"))?;
            self.by_position.insert(key, opening);
        }
        Ok(())
    }

    pub fn get(&self, pos: &Chess) -> Option<&Opening> {
        if pos.board().occupied().count() < Self::MIN_PIECES {
            return None;
        }
        self.by_position.get(&key(pos))
    }
}

fn parse_line(line: &str) -> anyhow::Result<(Zobrist64, Opening)> {
    let fields: Vec<&str> = line.split('\t').collect();
    let [eco, name, pgn] = fields[..].try_into().context("expected 3 fields")?;
    ensure!(!line.contains(['"', '\\']), "unexpected special characters");
    let mut pos = Chess::default();
    for token in pgn.split(' ').filter(|token| !token.ends_with('.')) {
        let m = token.parse::<SanPlus>()?.san.to_move(&pos)?;
        pos.play_unchecked(m);
    }
    Ok((
        key(&pos),
        Opening {
            eco: eco.to_owned(),
            name: name.to_owned(),
        },
    ))
}

fn key(pos: &Chess) -> Zobrist64 {
    pos.zobrist_hash(EnPassantMode::Legal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_openings() {
        let mut openings = Openings::default();
        for tsv in [
            "eco\tname\tpgn\nB00\tKing's Pawn Game\t1. e4\n",
            "eco\tname\tpgn\nC20\tKing's Pawn Game\t1. e4 e5\n",
        ] {
            openings.add(tsv).unwrap();
        }
        assert_eq!(openings.by_position.len(), 2);

        let mut pos = Chess::default();
        assert_eq!(openings.get(&pos), None);
        for (san, eco) in [("e4", "B00"), ("e5", "C20")] {
            let m = san.parse::<SanPlus>().unwrap().san.to_move(&pos).unwrap();
            pos.play_unchecked(m);
            assert_eq!(openings.get(&pos).unwrap().eco, eco);
        }
    }

    #[test]
    fn test_invalid() {
        for tsv in [
            "",
            "eco\tname\tpgn\n",
            "<html>",
            "eco\tname\tpgn\nB00\tKing's Pawn Game\n",
            "eco\tname\tpgn\nB00\tKing's Pawn Game\t1. e5\n",
            "eco\tname\tpgn\nB00\t\"King's Pawn\" Game\t1. e4\n",
        ] {
            assert!(Openings::default().add(tsv).is_err(), "{tsv:?}");
        }
    }
}
