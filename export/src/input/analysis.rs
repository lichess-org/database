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
    data: String,
}

impl RawAnalysis {
    pub fn projection() -> Document {
        doc! {
            "ply": 1,
            "date": 1,
            "data": 1,
        }
    }

    pub fn parse(&self) -> anyhow::Result<Analysis> {
        Ok(Analysis {
            start_ply: self.start_ply,
            date: self.date,
            evals: self
                .data
                .split(';')
                .enumerate()
                .map(|(index, info)| {
                    let ply = usize::from(self.start_ply.0) + index + 1;
                    parse_eval(info, ply.is_multiple_of(2))
                        .with_context(|| format!("invalid analysis data {info:?}"))
                })
                .collect::<anyhow::Result<_>>()?,
        })
    }
}

#[derive(Debug, Clone)]
pub struct Analysis {
    start_ply: Ply,
    pub date: DateTime,
    evals: Vec<Eval>,
}

impl Analysis {
    pub fn aligned(&self, start_ply: Ply, plies: u16) -> Vec<Eval> {
        let mut aligned = vec![Eval::default(); usize::from(plies)];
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
}

#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
pub struct Eval {
    pub cp: Option<i32>,
    pub mate: Option<i16>,
}

fn parse_eval(info: &str, white_to_move: bool) -> anyhow::Result<Eval> {
    let mut fields: Vec<&str> = info.split(',').collect();
    while fields.last().is_some_and(|field| field.is_empty()) {
        fields.pop();
    }
    ensure!(fields.len() <= 4, "too many fields");
    let cp_field = fields.first().copied().unwrap_or_default();
    let mate_field = fields.get(1).copied().unwrap_or_default();
    if let Ok(cp) = cp_field.parse() {
        return Ok(Eval {
            cp: Some(cp),
            mate: None,
        });
    }
    let white_mated = match mate_field {
        "+0" => false,
        _ => match mate_field.parse::<i32>() {
            Ok(0) => true,
            Ok(mate) => {
                return Ok(Eval {
                    cp: None,
                    mate: Some(i16::try_from(mate).context("mate out of range")?),
                });
            }
            Err(_) => return Ok(Eval::default()),
        },
    };
    Ok(Eval {
        cp: None,
        mate: (white_mated == white_to_move).then_some(0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analysis(start_ply: u16, data: &str) -> anyhow::Result<Analysis> {
        RawAnalysis {
            id: "abcdefgh".parse().unwrap(),
            start_ply: Ply(start_ply),
            date: DateTime::from_millis(0),
            data: data.to_owned(),
        }
        .parse()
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

    #[test]
    fn test_parse() {
        let parsed = analysis(0, "9;-22,,c5 Qa4,YI;;,-3,Qh5 g6 Qxf7#,d1h5;,5;x,7").unwrap();
        assert_eq!(
            parsed.evals,
            [cp(9), cp(-22), Eval::default(), mate(-3), mate(5), mate(7)]
        );
        assert!(analysis(0, "1,2,3,4,5").is_err());
        assert!(analysis(0, "1,2,3,4,,").is_ok());
        assert!(analysis(0, ",99999").is_err());
    }

    #[test]
    fn test_mate_given() {
        assert_eq!(analysis(0, ",+0").unwrap().evals, [mate(0)]);
        assert_eq!(analysis(0, ";,+0").unwrap().evals, [Eval::default(); 2]);
        assert_eq!(analysis(0, ",-0").unwrap().evals, [Eval::default()]);
        assert_eq!(analysis(0, ";,-0").unwrap().evals[1], mate(0));
        assert_eq!(analysis(0, ";,0").unwrap().evals[1], mate(0));
        assert_eq!(analysis(1, ",-0").unwrap().evals, [mate(0)]);
    }

    #[test]
    fn test_aligned() {
        let parsed = analysis(0, "1;2;3").unwrap();
        assert_eq!(parsed.aligned(Ply(0), 2), [cp(1), cp(2)]);
        assert_eq!(
            parsed.aligned(Ply(0), 4),
            [cp(1), cp(2), cp(3), Eval::default()]
        );
        assert_eq!(parsed.aligned(Ply(1), 3), [cp(2), cp(3), Eval::default()]);
        let parsed = analysis(1, "1;2").unwrap();
        assert_eq!(parsed.aligned(Ply(1), 2), [cp(1), cp(2)]);
        assert_eq!(parsed.aligned(Ply(0), 3), [Eval::default(), cp(1), cp(2)]);
    }
}
