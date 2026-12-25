use std::{
    collections::{BTreeMap, HashMap},
    env,
    fs::{self, File},
    ops::ControlFlow,
    path::{Path, PathBuf},
    str,
};

use mongodb::bson::{self, Bson};
use pgn_reader::{RawComment, RawTag, Reader, SanPlus, Visitor};
use shakmaty::san::San;

use crate::input::{Eval, RawAnalysis, RawGame};

pub fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, files);
            } else {
                files.insert(
                    path.strip_prefix(root).unwrap().to_owned(),
                    fs::read(&path).unwrap(),
                );
            }
        }
    }
    let mut files = BTreeMap::new();
    walk(dir, dir, &mut files);
    files
}

#[derive(Default)]
pub struct Pgn {
    pub tags: HashMap<String, String>,
    pub sans: Vec<San>,
    pub clocks: Vec<Option<i32>>,
    pub evals: Vec<Option<Eval>>,
}

impl Pgn {
    pub fn read(path: &Path) -> Pgn {
        Reader::new(File::open(path).unwrap())
            .read_game(&mut PgnVisitor)
            .unwrap()
            .unwrap()
    }

    pub fn tag(&self, name: &str) -> Option<&str> {
        self.tags.get(name).map(String::as_str)
    }
}

struct PgnVisitor;

impl Visitor for PgnVisitor {
    type Tags = Pgn;
    type Movetext = Pgn;
    type Output = Pgn;

    fn begin_tags(&mut self) -> ControlFlow<Pgn, Pgn> {
        ControlFlow::Continue(Pgn::default())
    }

    fn tag(&mut self, pgn: &mut Pgn, name: &[u8], value: RawTag<'_>) -> ControlFlow<Pgn> {
        pgn.tags.insert(
            str::from_utf8(name).unwrap().to_owned(),
            value.decode_utf8().unwrap().into_owned(),
        );
        ControlFlow::Continue(())
    }

    fn begin_movetext(&mut self, pgn: Pgn) -> ControlFlow<Pgn, Pgn> {
        ControlFlow::Continue(pgn)
    }

    fn san(&mut self, pgn: &mut Pgn, san_plus: SanPlus) -> ControlFlow<Pgn> {
        pgn.sans.push(san_plus.san);
        pgn.clocks.push(None);
        pgn.evals.push(None);
        ControlFlow::Continue(())
    }

    fn comment(&mut self, pgn: &mut Pgn, comment: RawComment<'_>) -> ControlFlow<Pgn> {
        let comment = str::from_utf8(comment.as_bytes()).unwrap();
        for command in comment.split('[').skip(1) {
            let command = command.split_once(']').unwrap().0;
            if let Some(clock) = command.strip_prefix("%clk ") {
                let [hours, minutes, seconds] = clock
                    .split(':')
                    .map(|part| part.parse::<i32>().unwrap())
                    .collect::<Vec<_>>()
                    .try_into()
                    .unwrap();
                *pgn.clocks.last_mut().unwrap() = Some((hours * 60 + minutes) * 60 + seconds);
            } else if let Some(eval) = command.strip_prefix("%eval ") {
                *pgn.evals.last_mut().unwrap() = Some(match eval.strip_prefix('#') {
                    Some(mate) => Eval {
                        cp: None,
                        mate: Some(mate.parse().unwrap()),
                    },
                    None => Eval {
                        cp: Some((eval.parse::<f64>().unwrap() * 100.0).round() as i32),
                        mate: None,
                    },
                });
            }
        }
        ControlFlow::Continue(())
    }

    fn end_game(&mut self, pgn: Pgn) -> Pgn {
        pgn
    }
}

fn raw_game(path: &Path) -> RawGame {
    let json: serde_json::Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    let document = |key: &str| match Bson::try_from(json[key].clone()).unwrap() {
        Bson::Document(document) => document,
        other => panic!("{key} is not a document: {other:?}"),
    };
    let mut raw: RawGame = bson::deserialize_from_document(document("game")).unwrap();
    if json.get("analysis").is_some() {
        let analysis: RawAnalysis = bson::deserialize_from_document(document("analysis")).unwrap();
        raw.analysis = Some(analysis.parse().unwrap());
    }
    raw
}

pub fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name)
}

pub fn fixtures() -> Vec<(String, RawGame, Pgn)> {
    let dir = fixture_path("games");
    let mut ids: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .map(|path| path.file_stem().unwrap().to_str().unwrap().to_owned())
        .collect();
    ids.sort();
    ids.into_iter()
        .map(|id| {
            let raw = raw_game(&dir.join(format!("{id}.json")));
            let pgn = Pgn::read(&dir.join(format!("{id}.pgn")));
            (id, raw, pgn)
        })
        .collect()
}
