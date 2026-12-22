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
    pub fn normalized_plies(&self, start_ply: Ply) -> Vec<Ply> {
        let mut plies: Vec<Ply> = self
            .0
            .iter()
            .filter_map(|&offer| {
                let color = Color::from_white(offer > 0);
                let ply = u16::try_from(offer.checked_abs()?).ok()?;
                let turn = Color::from_white(ply.is_multiple_of(2));
                let normalized = if turn == color {
                    ply.checked_add(1)?
                } else {
                    ply
                };
                normalized.checked_sub(start_ply.0).map(Ply)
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
        assert_eq!(offers.normalized_plies(Ply(0)), plies(&[5, 7, 10, 13, 30]));
        assert_eq!(offers.normalized_plies(Ply(1)), plies(&[4, 6, 9, 12, 29]));
        assert_eq!(offers.normalized_plies(Ply(8)), plies(&[2, 5, 22]));
        assert_eq!(DrawOffers(vec![4, 5]).normalized_plies(Ply(0)), plies(&[5]));
        assert_eq!(DrawOffers(vec![0]).normalized_plies(Ply(0)), plies(&[0]));
    }
}
