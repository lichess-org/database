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
    pub fn by_color(&self, color: Color, start_ply: Ply) -> Vec<Ply> {
        let mut plies: Vec<Ply> = self
            .0
            .iter()
            .filter_map(|&offer| match color {
                Color::White if offer > 0 => Some(offer),
                Color::Black if offer <= 0 => offer.checked_neg(),
                _ => None,
            })
            .filter_map(|ply| u16::try_from(ply).ok()?.checked_sub(start_ply.0))
            .map(Ply)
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
    fn test_by_color() {
        let offers = DrawOffers(vec![12, -9, 4, -30, 12]);
        assert_eq!(offers.by_color(Color::White, Ply(0)), plies(&[4, 12]));
        assert_eq!(offers.by_color(Color::Black, Ply(0)), plies(&[9, 30]));
        assert_eq!(offers.by_color(Color::White, Ply(1)), plies(&[3, 11]));
        assert_eq!(offers.by_color(Color::Black, Ply(1)), plies(&[8, 29]));
        assert_eq!(offers.by_color(Color::White, Ply(5)), plies(&[7]));
    }
}
