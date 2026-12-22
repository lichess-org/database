use shakmaty::{
    Bitboard, Move, Position, Role, Square, attacks,
    variant::{VariantPosition, WithPosition},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackedMoves(Vec<u8>);

impl PackedMoves {
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

pub struct PackedMovesEncoder {
    writer: BitWriter,
}

impl PackedMovesEncoder {
    pub fn with_capacity(plies: usize) -> PackedMovesEncoder {
        PackedMovesEncoder {
            writer: BitWriter {
                buf: Vec::with_capacity(plies + 1),
                acc: 0,
                len: 0,
            },
        }
    }

    pub fn encode_next(&mut self, pos: &VariantPosition, m: Move) {
        struct EncodeMove<'a> {
            writer: &'a mut BitWriter,
            m: Move,
        }

        impl WithPosition for EncodeMove<'_> {
            type Output = ();

            fn call<P: Position>(self, pos: &P) {
                encode_move(self.writer, pos, self.m);
            }
        }

        pos.with_position(EncodeMove {
            writer: &mut self.writer,
            m,
        });
    }

    pub fn finish(mut self) -> PackedMoves {
        self.writer.write(1, 1);
        if self.writer.len > 0 {
            self.writer.buf.push(self.writer.acc as u8);
        }
        PackedMoves(self.writer.buf)
    }
}

struct BitWriter {
    buf: Vec<u8>,
    acc: u64,
    len: u32,
}

impl BitWriter {
    fn write(&mut self, value: u64, bits: u32) {
        debug_assert!(bits <= 56 && value >> bits == 0);
        self.acc |= value << self.len;
        self.len += bits;
        while self.len >= 8 {
            self.buf.push(self.acc as u8);
            self.acc >>= 8;
            self.len -= 8;
        }
    }
}

fn bits_for(slots: usize) -> u32 {
    usize::BITS - slots.saturating_sub(1).leading_zeros()
}

fn role_index(role: Role) -> u64 {
    u64::from(role) - 1
}

fn square_index(sq: Square, mask: Bitboard) -> u64 {
    let below = mask & Bitboard((1 << u32::from(sq)) - 1);
    below.count() as u64
}

fn pseudo_legal_targets<P: Position>(pos: &P, role: Role, from: Square) -> Bitboard {
    match role {
        Role::Pawn => {
            let forward = pos.turn().fold_wb(8, -8);
            let one_step = Bitboard::from_square(from).shift(forward) & !pos.board().occupied();
            let two_step = one_step.shift(forward)
                & !pos.board().occupied()
                & pos.turn().fold_wb(Bitboard::SOUTH, Bitboard::NORTH);
            let ep = pos
                .maybe_ep_square()
                .map_or(Bitboard::EMPTY, Bitboard::from_square);
            let captures = attacks::pawn_attacks(pos.turn(), from) & (pos.them() | ep);
            one_step | two_step | captures
        }
        Role::Knight => attacks::knight_attacks(from) & !pos.us(),
        Role::Bishop => attacks::bishop_attacks(from, pos.board().occupied()) & !pos.us(),
        Role::Rook => attacks::rook_attacks(from, pos.board().occupied()) & !pos.us(),
        Role::Queen => attacks::queen_attacks(from, pos.board().occupied()) & !pos.us(),
        Role::King => {
            let mut targets = attacks::king_attacks(from) & !pos.us();
            if from.rank() == pos.turn().backrank() {
                targets.add(pos.castles().castling_rights() & pos.turn().backrank());
            }
            targets
        }
    }
}

fn encode_move<P: Position>(writer: &mut BitWriter, pos: &P, m: Move) {
    let piece_bits = bits_for(pos.us().count() + usize::from(pos.pockets().is_some()));
    if let Some(from) = m.from() {
        let targets = pseudo_legal_targets(pos, m.role(), from);
        let target_bits = bits_for(targets.count());
        writer.write(square_index(from, pos.us()), piece_bits);
        writer.write(square_index(m.to(), targets), target_bits);
        if let Some(promotion) = m.promotion() {
            writer.write(role_index(promotion), bits_for(6));
        } else if piece_bits == 0 && target_bits == 0 {
            writer.write(0, 1);
        }
    } else {
        writer.write(pos.us().count() as u64, piece_bits);
        writer.write(role_index(m.role()), bits_for(6));
        writer.write(u64::from(m.to()), bits_for(64));
    }
}

#[cfg(test)]
mod tests {
    use shakmaty::{CastlingMode, Rank, fen::Fen, san::San, variant::Variant};

    use super::*;

    struct BitReader<'a> {
        bytes: &'a [u8],
        pos: usize,
        len: usize,
    }

    impl BitReader<'_> {
        fn terminated(bytes: &[u8]) -> BitReader<'_> {
            let last = *bytes.last().unwrap();
            assert_ne!(last, 0);
            BitReader {
                bytes,
                pos: 0,
                len: bytes.len() * 8 - last.leading_zeros() as usize - 1,
            }
        }

        fn read(&mut self, bits: u32) -> u64 {
            let mut value = 0;
            for i in 0..bits as usize {
                let bit = (self.bytes[(self.pos + i) / 8] >> ((self.pos + i) % 8)) & 1;
                value |= u64::from(bit) << i;
            }
            self.pos += bits as usize;
            value
        }
    }

    fn decode_move<P: Position>(reader: &mut BitReader, pos: &P) -> Move {
        let piece_bits = bits_for(pos.us().count() + usize::from(pos.pockets().is_some()));
        let piece_index = reader.read(piece_bits) as usize;
        if piece_index < pos.us().count() {
            let from = pos.us().into_iter().nth(piece_index).unwrap();
            let role = pos.board().role_at(from).unwrap();
            let targets = pseudo_legal_targets(pos, role, from);
            let target_bits = bits_for(targets.count());
            let to = targets
                .into_iter()
                .nth(reader.read(target_bits) as usize)
                .unwrap();
            let promotion =
                if role == Role::Pawn && to.rank() == pos.turn().relative_rank(Rank::Eighth) {
                    Some(Role::try_from(reader.read(bits_for(6)) + 1).unwrap())
                } else {
                    if piece_bits == 0 && target_bits == 0 {
                        assert_eq!(reader.read(1), 0);
                    }
                    None
                };
            if role == Role::King && pos.us().contains(to) {
                Move::Castle {
                    king: from,
                    rook: to,
                }
            } else if role == Role::Pawn
                && from.file() != to.file()
                && !pos.board().occupied().contains(to)
            {
                Move::EnPassant { from, to }
            } else {
                Move::Normal {
                    role,
                    from,
                    capture: pos.board().role_at(to),
                    to,
                    promotion,
                }
            }
        } else {
            Move::Put {
                role: Role::try_from(reader.read(bits_for(6)) + 1).unwrap(),
                to: Square::new(reader.read(bits_for(64)) as u32),
            }
        }
    }

    fn assert_roundtrip(variant: Variant, fen: Option<&str>, sans: &[&str]) {
        let start = match fen {
            Some(fen) => VariantPosition::from_setup(
                variant,
                fen.parse::<Fen>().unwrap().into_setup(),
                CastlingMode::Chess960,
            )
            .unwrap(),
            None => VariantPosition::new(variant),
        };
        let mut pos = start.clone();
        let mut moves = Vec::new();
        let mut encoder = PackedMovesEncoder::with_capacity(sans.len());
        for san in sans {
            let m = san.parse::<San>().unwrap().to_move(&pos).unwrap();
            encoder.encode_next(&pos, m);
            pos.play_unchecked(m);
            moves.push(m);
        }
        let bytes = encoder.finish();

        let mut reader = BitReader::terminated(bytes.as_bytes());
        let mut pos = start;
        for m in moves {
            let decoded = decode_move(&mut reader, &pos);
            assert_eq!(decoded, m);
            pos.play_unchecked(decoded);
        }
        assert_eq!(reader.pos, reader.len);
    }

    #[test]
    fn test_roundtrip() {
        assert_roundtrip(
            Variant::Chess,
            None,
            &[
                "e4", "e5", "Nf3", "Nc6", "Bc4", "Nf6", "O-O", "Nxe4", "d4", "exd4", "Re1",
            ],
        );
        assert_roundtrip(
            Variant::Chess,
            Some("rk1KB3/b1q1QQQR/bnqQ1q2/1Rq1Q1q1/2q1rQ1q/6B1/6QQ/8 w - - 0 1"),
            &[
                "Qxc7+", "Qxc7+", "Qxc7+", "Qxc7+", "Qxc7+", "Qxc7+", "Bxc7+", "Kb7+", "Bb8+",
            ],
        );
        assert_roundtrip(
            Variant::Antichess,
            Some("8/3p4/4p3/4P3/8/8/8/8 b - - 0 1"),
            &["d5", "exd6"],
        );
        assert_roundtrip(
            Variant::Crazyhouse,
            None,
            &["e4", "d5", "exd5", "Qxd5", "P@e4", "Qxe4+", "Qe2", "P@d3"],
        );
        assert_roundtrip(
            Variant::Chess,
            Some("8/P7/8/8/8/8/8/k6K w - - 0 1"),
            &["a8=N"],
        );
    }

    #[test]
    fn test_empty() {
        assert_eq!(
            PackedMovesEncoder::with_capacity(0).finish().as_bytes(),
            [1]
        );
    }
}
