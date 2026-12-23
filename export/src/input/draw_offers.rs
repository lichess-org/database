use mongodb::bson::DateTime;
use serde::Deserialize;
use shakmaty::Color;

use crate::input::Ply;

// 2021-03-13T07:09:37.855Z
pub const DRAW_OFFERS_RECORDED_SINCE: DateTime = DateTime::from_millis(1_615_619_377_855);

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(transparent)]
pub struct DrawOffers(Vec<i32>);

impl DrawOffers {
    pub fn normalized_plies(&self, start_ply: Ply, last_ply: Ply) -> Vec<Ply> {
        let mut plies: Vec<Ply> = self
            .0
            .iter()
            .filter_map(|&offer| {
                let color = Color::from_white(offer > 0);
                let ply = u16::try_from(offer.checked_abs()?).ok()?;
                let turn = Color::from_white(ply.is_multiple_of(2));
                let normalized = if turn == color {
                    ply
                } else {
                    ply.checked_sub(1)?
                };
                (start_ply.0..=last_ply.0)
                    .contains(&normalized)
                    .then(|| Ply(normalized - start_ply.0))
            })
            .collect();
        plies.sort_unstable();
        plies.dedup();
        plies
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plies(raw: &[u16]) -> Vec<Ply> {
        raw.iter().copied().map(Ply).collect()
    }

    #[test]
    fn test_normalized_plies() {
        let offers = DrawOffers(vec![12, -9, 4, -30, 12, 7]);
        let normalized = |start, last| offers.normalized_plies(Ply(start), Ply(last));
        assert_eq!(normalized(0, 40), plies(&[4, 6, 9, 12, 29]));
        assert_eq!(normalized(1, 40), plies(&[3, 5, 8, 11, 28]));
        assert_eq!(normalized(8, 40), plies(&[1, 4, 21]));
        assert_eq!(normalized(0, 12), plies(&[4, 6, 9, 12]));
        assert_eq!(normalized(0, 11), plies(&[4, 6, 9]));
        assert_eq!(
            DrawOffers(vec![4, 5]).normalized_plies(Ply(0), Ply(9)),
            plies(&[4])
        );
        assert_eq!(
            DrawOffers(vec![0]).normalized_plies(Ply(0), Ply(9)),
            plies(&[])
        );
    }
}
