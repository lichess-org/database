use anyhow::{Context as _, ensure};
use mongodb::bson::{DateTime, Document, doc};
use serde::Deserialize;

use crate::input::{GameId, Ply};

#[derive(Debug, Clone, Deserialize)]
pub struct RawAnalysis {
    #[serde(rename = "_id")]
    pub id: GameId,
    #[serde(default, rename = "ply")]
    start_ply: Ply,
    date: DateTime,
    init: Option<String>,
    data: String,
}

impl RawAnalysis {
    pub fn projection() -> Document {
        doc! {
            "ply": 1,
            "date": 1,
            "init": 1,
            "data": 1,
        }
    }

    pub fn parse(&self) -> anyhow::Result<Analysis> {
        let init = self
            .init
            .as_deref()
            .and_then(|init| parse_eval(init, self.start_ply.0.is_multiple_of(2)).ok())
            .unwrap_or_default();
        let mut evals = Vec::with_capacity(self.data.bytes().filter(|&b| b == b';').count() + 2);
        evals.push(init);
        let mut has_variation = Vec::with_capacity(evals.capacity() - 1);
        for (index, info) in self.data.split(';').enumerate() {
            let ply = usize::from(self.start_ply.0) + index + 1;
            evals.push(
                parse_eval(info, ply.is_multiple_of(2))
                    .with_context(|| format!("invalid analysis data {info:?}"))?,
            );
            has_variation.push(info.trim_end_matches(',').split(',').count() > 2);
        }
        Ok(Analysis {
            start_ply: self.start_ply,
            date: self.date,
            evals,
            has_variation,
            implausible: self
                .init
                .iter()
                .flat_map(|init| init.split(';'))
                .chain(self.data.split(';'))
                .any(has_implausible_mate),
        })
    }
}

#[derive(Debug, Clone)]
pub struct Analysis {
    start_ply: Ply,
    pub date: DateTime,
    evals: Vec<Eval>,
    has_variation: Vec<bool>,
    /// If implausible mates were dropped, so that other evals are also suspect.
    pub implausible: bool,
}

impl Analysis {
    pub fn aligned(&self, start_ply: Ply, plies: u16) -> Vec<Eval> {
        let mut aligned = vec![Eval::default(); usize::from(plies) + 1];
        for (index, &eval) in self.evals.iter().enumerate() {
            if let Some(slot) = (usize::from(self.start_ply.0) + index)
                .checked_sub(usize::from(start_ply.0))
                .and_then(|i| aligned.get_mut(i))
            {
                *slot = eval;
            }
        }
        aligned
    }

    /// Evals before and after the move played at `ply`, and if a better
    /// variation was given.
    pub fn move_evals(&self, ply: usize) -> Option<(Eval, Eval, bool)> {
        let index = ply.checked_sub(usize::from(self.start_ply.0))?;
        let has_variation = *self.has_variation.get(index)?;
        Some((self.evals[index], self.evals[index + 1], has_variation))
    }
}

#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
pub struct Eval {
    pub cp: Option<i32>,
    pub mate: Option<i16>,
}

/// Largest plausible mate distance, same as in fishnet. Based on `MAX_PLY` of
/// Stockfish, so generous, because mate distances are in moves.
const MAX_MATE: u16 = 246;

fn has_implausible_mate(info: &str) -> bool {
    info.split(',')
        .nth(1)
        .and_then(|mate| mate.parse::<i64>().ok())
        .is_some_and(|mate| mate.unsigned_abs() > MAX_MATE.into())
}

fn parse_eval(info: &str, white_to_move: bool) -> anyhow::Result<Eval> {
    let mut fields = info.trim_end_matches(',').split(',');
    let cp_field = fields.next().unwrap_or_default();
    let mate_field = fields.next().unwrap_or_default();
    ensure!(fields.nth(2).is_none(), "too many fields");
    if let Ok(cp) = cp_field.parse() {
        return Ok(Eval {
            cp: Some(cp),
            mate: None,
        });
    }
    // Rarely, the engine harness reported garbage like -1055088735 (I12az6VF).
    // Treat implausible mates as missing.
    let mate = match mate_field.parse::<i16>() {
        Ok(0) => {
            let white_mated = mate_field != "+0";
            (white_mated == white_to_move).then_some(0)
        }
        Ok(mate) => (mate.unsigned_abs() <= MAX_MATE).then_some(mate),
        Err(_) => None,
    };
    Ok(Eval { cp: None, mate })
}

#[cfg(test)]
mod tests {
    use mongodb::bson::{self, Bson};

    use super::*;

    fn analysis(start_ply: u16, init: Option<&str>, data: &str) -> anyhow::Result<Analysis> {
        RawAnalysis {
            id: "abcdefgh".parse().unwrap(),
            start_ply: Ply(start_ply),
            date: DateTime::from_millis(0),
            init: init.map(str::to_owned),
            data: data.to_owned(),
        }
        .parse()
    }

    fn evals(start_ply: u16, data: &str) -> Vec<Eval> {
        analysis(start_ply, None, data).unwrap().evals[1..].to_vec()
    }

    fn cp(cp: i32) -> Eval {
        Eval {
            cp: Some(cp),
            mate: None,
        }
    }

    fn mate(mate: i16) -> Eval {
        Eval {
            cp: None,
            mate: Some(mate),
        }
    }

    const NONE: Eval = Eval {
        cp: None,
        mate: None,
    };

    #[test]
    fn test_parse() {
        assert_eq!(
            evals(0, "9;-22,,c5 Qa4,YI;;,-3,Qh5 g6 Qxf7#,d1h5;,5;x,7"),
            [cp(9), cp(-22), NONE, mate(-3), mate(5), mate(7)]
        );
        assert!(analysis(0, None, "1,2,3,4,5").is_err());
        assert!(analysis(0, None, "1,2,3,4,,").is_ok());
    }

    #[test]
    fn test_implausible_mate() {
        // From I12az6VF
        assert_eq!(
            evals(0, "-1123;,-1055088735;-875;,-1071177782"),
            [cp(-1123), NONE, cp(-875), NONE]
        );
        assert_eq!(
            evals(0, ",246;,-246;,247;,-247;,-32768;,32768"),
            [mate(246), mate(-246), NONE, NONE, NONE, NONE]
        );

        let implausible = |init, data| analysis(0, init, data).unwrap().implausible;
        assert!(implausible(None, "-1123;,-1055088735;-875"));
        assert!(implausible(None, "1;,247"));
        assert!(implausible(Some(",-247"), "1"));
        assert!(!implausible(Some("19"), "1000;;,246;,-246,e4 e5,e2e4;,+0"));
    }

    #[test]
    fn test_start_ply() {
        let start_ply = |ply: Bson| {
            bson::deserialize_from_document::<RawAnalysis>(doc! {
                "_id": "6xMFbabp",
                "ply": ply,
                "date": DateTime::from_millis(0),
                "data": "5",
            })
            .map(|analysis| analysis.start_ply)
        };
        assert_eq!(start_ply(Bson::Int32(1)).unwrap(), Ply(1));
        assert_eq!(start_ply(Bson::Int64(1)).unwrap(), Ply(1));
        assert_eq!(start_ply(Bson::Double(1.0)).unwrap(), Ply(1));
        assert!(start_ply(Bson::Double(1.5)).is_err());
        assert!(start_ply(Bson::Int32(-1)).is_err());
        assert!(start_ply(Bson::Int32(65_536)).is_err());
    }

    #[test]
    fn test_init() {
        assert_eq!(analysis(0, None, "5").unwrap().evals, [NONE, cp(5)]);
        assert_eq!(analysis(0, Some("19"), "5").unwrap().evals, [cp(19), cp(5)]);
        assert_eq!(
            analysis(0, Some(",-4"), "5").unwrap().evals,
            [mate(-4), cp(5)]
        );
        assert_eq!(
            analysis(0, Some("1,2,3,4,5"), "5").unwrap().evals,
            [NONE, cp(5)]
        );
    }

    #[test]
    fn test_mate_given() {
        assert_eq!(evals(0, ",+0"), [mate(0)]);
        assert_eq!(evals(0, ";,+0"), [NONE; 2]);
        assert_eq!(evals(0, ",-0"), [NONE]);
        assert_eq!(evals(0, ";,-0")[1], mate(0));
        assert_eq!(evals(0, ";,0")[1], mate(0));
        assert_eq!(evals(1, ",-0"), [mate(0)]);
    }

    #[test]
    fn test_aligned() {
        let parsed = analysis(0, Some("10"), "1;2;3").unwrap();
        assert_eq!(parsed.aligned(Ply(0), 2), [cp(10), cp(1), cp(2)]);
        assert_eq!(
            parsed.aligned(Ply(0), 4),
            [cp(10), cp(1), cp(2), cp(3), NONE]
        );
        assert_eq!(parsed.aligned(Ply(1), 3), [cp(1), cp(2), cp(3), NONE]);
        let parsed = analysis(1, None, "1;2").unwrap();
        assert_eq!(parsed.aligned(Ply(1), 2), [NONE, cp(1), cp(2)]);
        assert_eq!(parsed.aligned(Ply(0), 3), [NONE, NONE, cp(1), cp(2)]);
    }
}
