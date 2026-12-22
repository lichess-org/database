use std::fmt;

use anyhow::{Context as _, bail};
use serde::Deserialize;
use shakmaty::{CastlingSide, File, Rank, Role, Square, san::San};

use crate::input::Ply;

#[derive(Debug, Clone, Default)]
pub struct BinaryPgnMoves(Box<[u8]>);

impl BinaryPgnMoves {
    pub fn decode(&self, plies: Ply) -> anyhow::Result<Vec<San>> {
        let mut sans = Vec::with_capacity(usize::from(plies.0));
        let mut bytes = &self.0[..];
        while sans.len() < usize::from(plies.0) {
            let Some(&b1) = bytes.first() else {
                break;
            };
            let (san, len) = match b1 >> 6 {
                0 => (simple_pawn(b1), 1),
                1 => (simple_piece(b1, byte(bytes, 1)?)?, 2),
                2 => (full_pawn(b1, byte(bytes, 1)?)?, 2),
                _ => (full_piece(b1, byte(bytes, 1)?, byte(bytes, 2)?)?, 3),
            };
            sans.push(san);
            bytes = &bytes[len..];
        }
        Ok(sans)
    }
}

impl<'de> Deserialize<'de> for BinaryPgnMoves {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct BinaryPgnMovesVisitor;

        impl serde::de::Visitor<'_> for BinaryPgnMovesVisitor {
            type Value = BinaryPgnMoves;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("binary pgn moves")
            }

            fn visit_bytes<E: serde::de::Error>(self, bytes: &[u8]) -> Result<BinaryPgnMoves, E> {
                Ok(BinaryPgnMoves(bytes.into()))
            }
        }

        deserializer.deserialize_bytes(BinaryPgnMovesVisitor)
    }
}

fn byte(bytes: &[u8], index: usize) -> anyhow::Result<u8> {
    bytes
        .get(index)
        .copied()
        .context("truncated binary pgn move")
}

fn square(b: u8) -> Square {
    let b = u32::from(b & 0x3f);
    Square::from_coords(File::new(b >> 3), Rank::new(b & 7))
}

fn check_suffix(bits: u8) -> anyhow::Result<()> {
    if bits > 2 {
        bail!("invalid check suffix {bits}");
    }
    Ok(())
}

fn piece(bits: u8) -> anyhow::Result<Result<Role, CastlingSide>> {
    Ok(match bits {
        1 => Ok(Role::King),
        2 => Ok(Role::Queen),
        3 => Ok(Role::Rook),
        4 => Ok(Role::Knight),
        5 => Ok(Role::Bishop),
        6 => Err(CastlingSide::KingSide),
        7 => Err(CastlingSide::QueenSide),
        _ => bail!("invalid piece {bits}"),
    })
}

fn simple_pawn(b1: u8) -> San {
    San::Normal {
        role: Role::Pawn,
        file: None,
        rank: None,
        capture: false,
        to: square(b1),
        promotion: None,
    }
}

fn simple_piece(b1: u8, b2: u8) -> anyhow::Result<San> {
    check_suffix((b2 & 0x1f) >> 3)?;
    if b2 & 0x02 != 0 {
        let role = match b2 >> 5 {
            1 => Role::Pawn,
            2 => Role::Queen,
            3 => Role::Rook,
            4 => Role::Knight,
            5 => Role::Bishop,
            bits => bail!("invalid drop piece {bits}"),
        };
        return Ok(San::Put {
            role,
            to: square(b1),
        });
    }
    Ok(match piece(b2 >> 5)? {
        Ok(role) => San::Normal {
            role,
            file: None,
            rank: None,
            capture: b2 & 0x04 != 0,
            to: square(b1),
            promotion: None,
        },
        Err(side) => San::Castle(side),
    })
}

fn full_pawn(b1: u8, b2: u8) -> anyhow::Result<San> {
    check_suffix((b2 & 0x3f) >> 4)?;
    let to = square(b1);
    let file = match b2 >> 6 {
        1 => Some(
            to.file()
                .offset(-1)
                .context("pawn capture from beyond the a-file")?,
        ),
        2 => Some(
            to.file()
                .offset(1)
                .context("pawn capture from beyond the h-file")?,
        ),
        _ => None,
    };
    let promotion = match (b2 & 0x0f) >> 1 {
        0 => None,
        1 => Some(Role::Queen),
        2 => Some(Role::Rook),
        3 => Some(Role::Knight),
        4 => Some(Role::Bishop),
        6 => Some(Role::King),
        bits => bail!("invalid promotion {bits}"),
    };
    Ok(San::Normal {
        role: Role::Pawn,
        file,
        rank: None,
        capture: file.is_some(),
        to,
        promotion,
    })
}

fn full_piece(b1: u8, b2: u8, b3: u8) -> anyhow::Result<San> {
    check_suffix((b2 & 0x1f) >> 3)?;
    let Ok(role) = piece(b2 >> 5)? else {
        bail!("castling with disambiguation");
    };
    let (file, rank) = match b3 >> 6 {
        0 => (Some(File::new(u32::from(b3 & 7))), None),
        1 => (None, Some(Rank::new(u32::from(b3 & 7)))),
        _ => {
            let from = square(b3);
            (Some(from.file()), Some(from.rank()))
        }
    };
    Ok(San::Normal {
        role,
        file,
        rank,
        capture: b2 & 0x04 != 0,
        to: square(b1),
        promotion: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(bytes: &[u8], plies: u16) -> Vec<String> {
        BinaryPgnMoves(bytes.into())
            .decode(Ply(plies))
            .unwrap()
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    fn pos(square: &str) -> u8 {
        let b = square.as_bytes();
        ((b[0] - b'a') << 3) + (b[1] - b'1')
    }

    #[test]
    fn test_decode() {
        let bytes = [
            pos("e4"),
            (1 << 6) + pos("f3"),
            (4 << 5),
            (2 << 6) + pos("d5"),
            (1 << 6) + (1 << 4),
            (2 << 6) + pos("e8"),
            (1 << 1),
            (3 << 6) + pos("d7"),
            (4 << 5) + (1 << 2),
            1,
            (3 << 6) + pos("d7"),
            (3 << 5),
            (2 << 6) + pos("a1"),
            (1 << 6),
            (6 << 5) + (1 << 3),
            (1 << 6) + pos("e5"),
            (1 << 5) + (1 << 1),
        ];
        assert_eq!(
            decode(&bytes, 100),
            ["e4", "Nf3", "cxd5", "e8=Q", "Nbxd7", "Ra1d7", "O-O", "@e5"]
        );
        assert_eq!(decode(&bytes, 2), ["e4", "Nf3"]);
        assert_eq!(decode(&[], 10), Vec::<String>::new());
    }

    #[test]
    fn test_invalid() {
        let decode = |bytes: &[u8]| BinaryPgnMoves(bytes.into()).decode(Ply(10));
        assert!(decode(&[(1 << 6) + pos("f3")]).is_err());
        assert!(decode(&[(1 << 6) + pos("f3"), 0]).is_err());
        assert!(decode(&[(1 << 6) + pos("f3"), (4 << 5) + (3 << 3)]).is_err());
        assert!(decode(&[(2 << 6) + pos("a5"), (1 << 6)]).is_err());
        assert!(decode(&[(2 << 6) + pos("e8"), (5 << 1)]).is_err());
    }
}
