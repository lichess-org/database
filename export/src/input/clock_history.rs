use anyhow::{Context as _, ensure};
use mongodb::bson::Binary;
use serde::Deserialize;

#[derive(Debug, Default, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Centis(pub i32);

impl Centis {
    pub fn round_seconds(self) -> i32 {
        (f64::from(self.0 as f32 * 0.01) + 0.5).floor() as i32
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(from = "Binary")]
pub struct ClockHistory(Vec<u8>);

impl From<Binary> for ClockHistory {
    fn from(binary: Binary) -> ClockHistory {
        ClockHistory(binary.bytes)
    }
}

impl ClockHistory {
    pub fn decode(&self, start: Centis, flagged: bool) -> anyhow::Result<Vec<Centis>> {
        if self.0.is_empty() {
            Ok(if flagged { vec![Centis(0)] } else { Vec::new() })
        } else {
            decode(&self.0, start.0, flagged)
        }
    }
}

const CENTI_CUTOFF: i32 = 1000;

fn decode(bytes: &[u8], start: i32, flagged: bool) -> anyhow::Result<Vec<Centis>> {
    let mut reader = BitReader::new(bytes);
    let truncated_start = start >> 3;

    let num_moves = reader.read_unsigned()?.wrapping_add(1);
    ensure!(
        num_moves > 0 && usize::try_from(num_moves).is_ok_and(|n| n * 6 <= reader.remaining_bits()),
        "invalid clock history length {num_moves}"
    );
    let mut values = Vec::with_capacity(num_moves as usize + usize::from(flagged));
    for _ in 0..num_moves {
        values.push(reader.read_signed()?);
    }

    let max_idx = values.len() - 1;
    if max_idx < 32 {
        let estimate = truncated_start
            .wrapping_sub(((truncated_start.wrapping_mul(max_idx as i32)) as u32 >> 5) as i32);
        values[max_idx] = values[max_idx].wrapping_add(estimate);
    }

    let end = values[max_idx];
    decode_linear(&mut values, -1, truncated_start, max_idx as isize, end);

    for value in &mut values[..max_idx] {
        let rounded = value.wrapping_shl(3);
        *value = rounded
            | if rounded < CENTI_CUTOFF {
                reader.read_bits(3)? as i32
            } else {
                3
            };
    }
    values[max_idx] = values[max_idx].wrapping_shl(3) | reader.read_bits(3)? as i32;
    if flagged {
        values.push(0);
    }

    Ok(values.into_iter().map(Centis).collect())
}

fn decode_linear(dest: &mut [i32], start_idx: isize, start: i32, end_idx: isize, end: i32) {
    let mid_idx = (start_idx + end_idx) >> 1;
    if start_idx != mid_idx {
        let mid = dest[mid_idx as usize].wrapping_add(start.wrapping_add(end) >> 1);
        dest[mid_idx as usize] = mid;
        decode_linear(dest, start_idx, start, mid_idx, mid);
        decode_linear(dest, mid_idx, mid, end_idx, end);
    }
}

struct BitReader<'a> {
    bytes: &'a [u8],
    index: usize,
    buffer: u64,
    available: u32,
}

impl BitReader<'_> {
    fn new(bytes: &[u8]) -> BitReader<'_> {
        BitReader {
            bytes,
            index: 0,
            buffer: 0,
            available: 0,
        }
    }

    fn remaining_bits(&self) -> usize {
        (self.bytes.len() - self.index) * 8 + self.available as usize
    }

    fn read_bits(&mut self, n: u32) -> anyhow::Result<u32> {
        while self.available < n {
            let byte = self
                .bytes
                .get(self.index)
                .context("truncated clock history")?;
            self.index += 1;
            self.buffer = (self.buffer << 8) | u64::from(*byte);
            self.available += 8;
        }
        self.available -= n;
        Ok(((self.buffer >> self.available) & ((1 << n) - 1)) as u32)
    }

    fn read_unsigned(&mut self) -> anyhow::Result<i32> {
        let mut n = self.read_bits(6)? as i32;
        if n > 0x1f {
            n &= 0x1f;
            let mut shift = 5u32;
            loop {
                let cur = self.read_bits(4)? as i32;
                if cur > 0x07 {
                    n |= (cur & 0x07).wrapping_shl(shift);
                    shift = shift.wrapping_add(3);
                } else {
                    n |= cur.wrapping_shl(shift);
                    break;
                }
            }
        }
        Ok(n)
    }

    fn read_signed(&mut self) -> anyhow::Result<i32> {
        let n = self.read_unsigned()?;
        Ok(((n as u32) >> 1) as i32 ^ -(n & 1))
    }
}

#[cfg(test)]
mod tests {
    use shakmaty::{ByColor, Color};

    use super::*;
    use crate::testing::fixtures;

    struct BitWriter {
        bytes: Vec<u8>,
        buffer: u64,
        pending: u32,
    }

    impl BitWriter {
        fn write_bits(&mut self, data: i32, n: u32) {
            self.buffer = (self.buffer << n) | (data as u64 & ((1 << n) - 1));
            self.pending += n;
            while self.pending >= 8 {
                self.pending -= 8;
                self.bytes.push((self.buffer >> self.pending) as u8);
            }
        }

        fn write_unsigned(&mut self, n: i32) {
            if n & !0x1f == 0 {
                self.write_bits(n, 6);
            } else {
                self.write_bits(n | 0x20, 6);
                let mut remaining = (n as u32) >> 5;
                while remaining & !0x07 != 0 {
                    self.write_bits((remaining | 0x08) as i32, 4);
                    remaining >>= 3;
                }
                self.write_bits(remaining as i32, 4);
            }
        }

        fn finish(mut self) -> Vec<u8> {
            if self.pending > 0 {
                self.write_bits(0, 8 - self.pending);
            }
            self.bytes
        }
    }

    fn encode_linear(dest: &mut [i32], start_idx: isize, start: i32, end_idx: isize, end: i32) {
        let mid_idx = (start_idx + end_idx) >> 1;
        if start_idx != mid_idx {
            let mid = dest[mid_idx as usize];
            dest[mid_idx as usize] = mid - ((start + end) >> 1);
            encode_linear(dest, start_idx, start, mid_idx, mid);
            encode_linear(dest, mid_idx, mid, end_idx, end);
        }
    }

    fn encode(centis: &[i32], start: i32) -> Vec<u8> {
        if centis.is_empty() {
            return Vec::new();
        }
        let truncated_start = start >> 3;
        let mut encoded: Vec<i32> = centis.iter().map(|c| c >> 3).collect();
        let max_idx = encoded.len() - 1;
        let end = encoded[max_idx];
        encode_linear(&mut encoded, -1, truncated_start, max_idx as isize, end);
        if max_idx < 32 {
            encoded[max_idx] -=
                truncated_start - ((truncated_start * max_idx as i32) as u32 >> 5) as i32;
        }
        let mut writer = BitWriter {
            bytes: Vec::new(),
            buffer: 0,
            pending: 0,
        };
        writer.write_unsigned(max_idx as i32);
        for value in encoded {
            writer.write_unsigned((value << 1) ^ (value >> 31));
        }
        for &c in &centis[..max_idx] {
            if c < CENTI_CUTOFF {
                writer.write_bits(c, 3);
            }
        }
        writer.write_bits(centis[max_idx], 3);
        writer.finish()
    }

    fn assert_restored(times: &[i32], start: i32) {
        let history = ClockHistory(encode(times, start));
        let restored = history.decode(Centis(start), false).unwrap();
        assert_eq!(restored.len(), times.len());
        for (time, restored) in times.iter().zip(restored) {
            assert!((time - restored.0).abs() <= 4, "{time} vs {restored:?}");
            if *time < CENTI_CUTOFF {
                assert_eq!(*time, restored.0);
            }
        }
    }

    #[test]
    fn test_empty() {
        let history = ClockHistory(Vec::new());
        assert_eq!(history.decode(Centis(720_000), false).unwrap(), vec![]);
        assert_eq!(
            history.decode(Centis(720_000), true).unwrap(),
            vec![Centis(0)]
        );
    }

    #[test]
    fn test_restore() {
        let hour = 60 * 60 * 100;
        let day = 24 * hour;
        assert_restored(&[1234], 12345);
        assert_restored(
            &[
                0, 3, 6, 9, 12, 15, 18, 21, 24, 27, 30, 33, 36, 39, 42, 45, 48, 51, 54, 57, 60, 63,
                66, 69, 72, 75, 78, 81, 84, 87, 90, 93, 96, 99, 102, 105, 108, 199, 333, 567, 666,
                2000, 30,
            ]
            .map(|t| 21000 - 10 * t),
            2 * hour,
        );
        assert_restored(
            &[118, 204, 80, 191, 75, 230, 48, 258].map(|t| 2 * day - t),
            2 * day,
        );
        assert_restored(&[5009, 4321, 2999, 321, 3044, 21, 2055, 77], 6000);
        assert_restored(&[999, 1000, 1001, 7, 0], 18000);
    }

    #[test]
    fn test_flagged() {
        let history = ClockHistory(encode(&[5000, 4000], 6000));
        let restored = history.decode(Centis(6000), true).unwrap();
        assert_eq!(restored.len(), 3);
        assert_eq!(restored[2], Centis(0));
    }

    #[test]
    fn test_truncated() {
        let mut bytes = encode(&[5009, 4321, 2999, 321, 3044, 21, 2055, 77], 6000);
        bytes.truncate(bytes.len() - 2);
        assert!(ClockHistory(bytes).decode(Centis(6000), false).is_err());
    }

    #[test]
    fn test_round_seconds() {
        assert_eq!(Centis(0).round_seconds(), 0);
        assert_eq!(Centis(49).round_seconds(), 0);
        assert_eq!(Centis(50).round_seconds(), 1);
        assert_eq!(Centis(149).round_seconds(), 1);
        assert_eq!(Centis(150).round_seconds(), 2);
        assert_eq!(Centis(6003).round_seconds(), 60);
        assert_eq!(Centis(-50).round_seconds(), 0);
        assert_eq!(Centis(-51).round_seconds(), -1);
    }

    #[test]
    fn test_like_pgn_exports() {
        for (id, raw, pgn) in fixtures() {
            let (Some(clock), Some(white), Some(black)) = (
                raw.clock,
                &raw.white_clock_history,
                &raw.black_clock_history,
            ) else {
                assert!(pgn.clocks.iter().all(Option::is_none), "{id}");
                continue;
            };
            let mut expected = ByColor::<Vec<i32>>::default();
            let turn = |ply: usize| {
                Color::from_white((usize::from(raw.start_ply.0) + ply).is_multiple_of(2))
            };
            for (ply, pgn_clock) in pgn.clocks.iter().enumerate() {
                expected.get_mut(turn(ply)).push(pgn_clock.unwrap());
            }
            let to_move = turn(pgn.clocks.len());
            let flagged = pgn.tag("Termination") == Some("Time forfeit");

            for (color, history) in [(Color::White, white), (Color::Black, black)] {
                let decoded: Vec<i32> = history
                    .decode(clock.limit(), flagged && color == to_move)
                    .unwrap()
                    .into_iter()
                    .map(Centis::round_seconds)
                    .collect();
                let (moves, final_turn) =
                    decoded.split_at(expected.get(color).len().min(decoded.len()));
                assert_eq!(moves, expected.get(color), "{id} {color}");
                if color != to_move {
                    assert!(final_turn.is_empty(), "{id} {color}");
                } else if flagged {
                    assert_eq!(final_turn, [0], "{id} {color}");
                } else {
                    assert!(final_turn.len() <= 1, "{id} {color}");
                }
            }
        }
    }
}
