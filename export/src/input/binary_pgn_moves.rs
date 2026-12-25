use anyhow::{Context as _, bail};
use mongodb::bson::Binary;
use serde::Deserialize;
use shakmaty::{
    CastlingSide, File, Rank, Role, Square,
    san::{San, SanPlus, Suffix},
};

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(from = "Binary")]
pub struct BinaryPgnMoves(Vec<u8>);

impl From<Binary> for BinaryPgnMoves {
    fn from(binary: Binary) -> BinaryPgnMoves {
        BinaryPgnMoves(binary.bytes)
    }
}

impl BinaryPgnMoves {
    pub fn decode(&self, plies: u16) -> anyhow::Result<Vec<SanPlus>> {
        let mut sans = Vec::with_capacity(usize::from(plies));
        let mut bytes = &self.0[..];
        while sans.len() < usize::from(plies)
            && let Some(&b1) = bytes.first()
        {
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

fn check_suffix(bits: u8) -> anyhow::Result<Option<Suffix>> {
    Ok(match bits {
        0 => None,
        1 => Some(Suffix::Check),
        2 => Some(Suffix::Checkmate),
        _ => bail!("invalid check suffix {bits}"),
    })
}

enum Piece {
    Role(Role),
    Castle(CastlingSide),
}

fn piece(bits: u8) -> anyhow::Result<Piece> {
    Ok(match bits {
        1 => Piece::Role(Role::King),
        2 => Piece::Role(Role::Queen),
        3 => Piece::Role(Role::Rook),
        4 => Piece::Role(Role::Knight),
        5 => Piece::Role(Role::Bishop),
        6 => Piece::Castle(CastlingSide::KingSide),
        7 => Piece::Castle(CastlingSide::QueenSide),
        _ => bail!("invalid piece {bits}"),
    })
}

fn simple_pawn(b1: u8) -> SanPlus {
    SanPlus {
        san: San::Normal {
            role: Role::Pawn,
            file: None,
            rank: None,
            capture: false,
            to: square(b1),
            promotion: None,
        },
        suffix: None,
    }
}

fn simple_piece(b1: u8, b2: u8) -> anyhow::Result<SanPlus> {
    let suffix = check_suffix((b2 & 0x1f) >> 3)?;
    if b2 & 0x02 != 0 {
        let role = match b2 >> 5 {
            1 => Role::Pawn,
            2 => Role::Queen,
            3 => Role::Rook,
            4 => Role::Knight,
            5 => Role::Bishop,
            bits => bail!("invalid drop piece {bits}"),
        };
        return Ok(SanPlus {
            san: San::Put {
                role,
                to: square(b1),
            },
            suffix,
        });
    }
    let san = match piece(b2 >> 5)? {
        Piece::Role(role) => San::Normal {
            role,
            file: None,
            rank: None,
            capture: b2 & 0x04 != 0,
            to: square(b1),
            promotion: None,
        },
        Piece::Castle(side) => San::Castle(side),
    };
    Ok(SanPlus { san, suffix })
}

fn full_pawn(b1: u8, b2: u8) -> anyhow::Result<SanPlus> {
    let suffix = check_suffix((b2 & 0x3f) >> 4)?;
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
    let san = San::Normal {
        role: Role::Pawn,
        file,
        rank: None,
        capture: file.is_some(),
        to,
        promotion,
    };
    Ok(SanPlus { san, suffix })
}

fn full_piece(b1: u8, b2: u8, b3: u8) -> anyhow::Result<SanPlus> {
    let suffix = check_suffix((b2 & 0x1f) >> 3)?;
    let Piece::Role(role) = piece(b2 >> 5)? else {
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
    let san = San::Normal {
        role,
        file,
        rank,
        capture: b2 & 0x04 != 0,
        to: square(b1),
        promotion: None,
    };
    Ok(SanPlus { san, suffix })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(bytes: &[u8], plies: u16) -> Vec<String> {
        BinaryPgnMoves(bytes.into())
            .decode(plies)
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
            decode(&bytes, 8),
            [
                "e4", "Nf3", "cxd5+", "e8=Q", "Nbxd7", "Ra1d7", "O-O+", "@e5"
            ]
        );
        assert_eq!(decode(&bytes, 2), ["e4", "Nf3"]);
        assert_eq!(decode(&[], 0), Vec::<String>::new());
        assert_eq!(decode(&[], 1), Vec::<String>::new());
        assert_eq!(decode(&[pos("e4")], 10), ["e4"]);
    }

    #[test]
    fn test_invalid() {
        let decode = |bytes: &[u8]| BinaryPgnMoves(bytes.into()).decode(10);
        assert!(decode(&[(1 << 6) + pos("f3")]).is_err());
        assert!(decode(&[(1 << 6) + pos("f3"), 0]).is_err());
        assert!(decode(&[(1 << 6) + pos("f3"), (4 << 5) + (3 << 3)]).is_err());
        assert!(decode(&[(2 << 6) + pos("a5"), (1 << 6)]).is_err());
        assert!(decode(&[(2 << 6) + pos("e8"), (5 << 1)]).is_err());
    }
}
