use std::{
    collections::{HashMap, HashSet, VecDeque, hash_map::Entry},
    fs::{self, File},
    io::{self, Write as _},
    mem,
    num::NonZero,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender, SyncSender, TryRecvError},
    },
    thread,
};

use anyhow::Context as _;
use mongodb::bson::DateTime;
use shakmaty::{ByColor, Color};
use zstd::{bulk::Compressor, zstd_safe::CParameter};

use crate::{
    games::create_dir_all_durable,
    input::{LilaVariant, RawGame},
    month::Month,
    output::{Openings, append_pgn},
    players::Players,
};

const COMPRESSION_LEVEL: i32 = 19;

// Like pzstd at this level
const FRAME_SIZE: usize = 32 << 20;

// 2015-04-11T10:00:00Z, previously with a different starting position
const HORDE_SINCE: DateTime = DateTime::from_millis(1_428_746_400_000);

/// Writes `<variant>/lichess_db_<variant>_rated_<month>.pgn.zst`, for files
/// that do not exist yet.
///
/// Unlike the parquet files, these contain all games *started* in the respective
/// month, including aborted and unfinished games.
///
/// Also records the number of games in `<variant>/counts.txt`.
pub struct Pgns {
    dir: PathBuf,
    openings: Option<Openings>,
    threads: NonZero<usize>,
    frame_size: usize,
    compressors: Compressors,
    month: Option<Month>,
    files: HashMap<LilaVariant, Option<PgnFile>>, // None if already exported
}

impl Pgns {
    pub fn new(dir: PathBuf, openings: Option<Openings>, threads: NonZero<usize>) -> Pgns {
        Pgns {
            dir,
            openings,
            threads,
            frame_size: FRAME_SIZE,
            compressors: Compressors::spawn(threads),
            month: None,
            files: HashMap::new(),
        }
    }

    /// Batches must cover entire months, ordered by start of the game.
    pub fn push_batch(&mut self, batch: &[RawGame], players: &Players) -> anyhow::Result<()> {
        let month = |game: &RawGame| Month::from_date_time(game.start);
        for games in batch.chunk_by(|a, b| month(a) == month(b)) {
            let month = month(&games[0])
                .with_context(|| format!("start of game {} out of range", games[0].id))?;
            if self.month != Some(month) {
                self.finish()?;
                self.month = Some(month);
            }
            self.push_games(month, games, players)?;
        }
        Ok(())
    }

    fn push_games(
        &mut self,
        month: Month,
        games: &[RawGame],
        players: &Players,
    ) -> anyhow::Result<()> {
        for game in games.iter().filter(|game| is_exported(game)) {
            if let Entry::Vacant(entry) = self.files.entry(game.variant) {
                entry.insert(
                    PgnFile::create(&self.dir, game.variant, month).with_context(|| {
                        format!("failed to create {} pgn of {month}", game.variant.as_str())
                    })?,
                );
            }
        }

        let variants: &HashSet<LilaVariant> = &self
            .files
            .iter()
            .filter(|(_, file)| file.is_some())
            .map(|(&variant, _)| variant)
            .collect();
        let openings = self.openings.as_ref();
        let chunks = thread::scope(|scope| {
            let threads: Vec<_> = games
                .chunks(games.len().div_ceil(self.threads.get()))
                .map(|games| {
                    scope.spawn(move || {
                        let mut chunk = HashMap::<LilaVariant, Chunk>::new();
                        for game in games
                            .iter()
                            .filter(|game| is_exported(game) && variants.contains(&game.variant))
                        {
                            chunk
                                .entry(game.variant)
                                .or_default()
                                .push(game, players, openings)
                                .with_context(|| {
                                    format!("failed to write pgn of game {}", game.id)
                                })?;
                        }
                        Ok(chunk)
                    })
                })
                .collect();
            threads
                .into_iter()
                .map(|thread| thread.join().expect("pgn thread"))
                .collect::<anyhow::Result<Vec<_>>>()
        })?;

        for (variant, chunk) in chunks.into_iter().flatten() {
            if let Some(Some(file)) = self.files.get_mut(&variant) {
                file.push(&chunk, self.frame_size, &self.compressors)
                    .with_context(|| format!("failed to write {}", file.staged.display()))?;
            }
        }
        Ok(())
    }

    pub fn finish(&mut self) -> anyhow::Result<()> {
        for file in self.files.drain().filter_map(|(_, file)| file) {
            let target = file.target.clone();
            let games = file
                .commit(&self.compressors)
                .with_context(|| format!("failed to commit {}", target.display()))?;
            println!("exported {games} games to {}", target.display());
        }
        Ok(())
    }
}

fn is_exported(game: &RawGame) -> bool {
    match game.variant {
        LilaVariant::FromPosition => false,
        LilaVariant::Horde => game.start >= HORDE_SINCE,
        _ => true,
    }
}

#[derive(Default)]
struct Chunk {
    pgn: String,
    games: u64,
}

impl Chunk {
    fn push(
        &mut self,
        game: &RawGame,
        players: &Players,
        openings: Option<&Openings>,
    ) -> anyhow::Result<()> {
        let players = ByColor::new_with(|color: Color| players.pgn_player(game.user_id(color)));
        append_pgn(&mut self.pgn, game, players, openings)?;
        self.games += 1;
        Ok(())
    }
}

struct PgnFile {
    staged: PathBuf,
    target: PathBuf,
    file: File,
    buffer: Vec<u8>,
    frames: VecDeque<Receiver<io::Result<Vec<u8>>>>,
    games: u64,
}

impl PgnFile {
    fn create(dir: &Path, variant: LilaVariant, month: Month) -> io::Result<Option<PgnFile>> {
        let variant = variant.as_str();
        let name = format!("lichess_db_{variant}_rated_{month}.pgn.zst");
        let target = dir.join(variant).join(&name);
        if target.try_exists()? {
            return Ok(None);
        }
        let staging = dir.join(".staging");
        fs::create_dir_all(&staging)?;
        let staged = staging.join(name);
        Ok(Some(PgnFile {
            file: File::create(&staged)?,
            staged,
            target,
            buffer: Vec::new(),
            frames: VecDeque::new(),
            games: 0,
        }))
    }

    fn push(
        &mut self,
        chunk: &Chunk,
        frame_size: usize,
        compressors: &Compressors,
    ) -> anyhow::Result<()> {
        self.buffer.extend_from_slice(chunk.pgn.as_bytes());
        self.games += chunk.games;
        if self.buffer.len() >= frame_size {
            self.finish_frame(compressors)?;
        }
        while let Some(frame) = self.frames.front() {
            match frame.try_recv() {
                Ok(frame) => write_frame(&mut self.file, &frame?)?,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => anyhow::bail!("compressor thread died"),
            }
            self.frames.pop_front();
        }
        Ok(())
    }

    fn finish_frame(&mut self, compressors: &Compressors) -> anyhow::Result<()> {
        let frame = compressors.compress(mem::take(&mut self.buffer))?;
        self.frames.push_back(frame);
        Ok(())
    }

    fn commit(mut self, compressors: &Compressors) -> anyhow::Result<u64> {
        if !self.buffer.is_empty() {
            self.finish_frame(compressors)?;
        }
        for frame in mem::take(&mut self.frames) {
            let frame = frame.recv().context("compressor thread died")??;
            write_frame(&mut self.file, &frame)?;
        }
        self.file.sync_all()?;
        let parent = self.target.parent().context("pgn without parent")?;
        create_dir_all_durable(parent)?;
        // Count first, because it is not retried once the target exists
        self.update_counts(parent)
            .context("failed to update counts.txt")?;
        fs::rename(&self.staged, &self.target)?;
        File::open(parent)?.sync_all()?;
        Ok(self.games)
    }

    fn update_counts(&self, parent: &Path) -> anyhow::Result<()> {
        let name = self
            .target
            .file_name()
            .and_then(|name| name.to_str())
            .context("pgn without name")?;
        let path = parent.join("counts.txt");
        let old = match fs::read_to_string(&path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
            old => old?,
        };
        let mut counts = String::new();
        for line in old
            .lines()
            .filter(|line| line.split(' ').next() != Some(name))
        {
            counts.push_str(line);
            counts.push('\n');
        }
        counts.push_str(&format!("{name} {}\n", self.games));

        let staged = self.staged.with_file_name("counts.txt");
        let mut file = File::create(&staged)?;
        file.write_all(counts.as_bytes())?;
        file.sync_all()?;
        fs::rename(&staged, &path)?;
        File::open(parent)?.sync_all()?;
        Ok(())
    }
}

/// Precedes the frame with its size in a skippable frame, which is what allows
/// `pzstd` to decompress in parallel.
fn write_frame(file: &mut File, frame: &[u8]) -> anyhow::Result<()> {
    let mut header = [0; 12];
    header[..4].copy_from_slice(&0x184d_2a50_u32.to_le_bytes());
    header[4..8].copy_from_slice(&4_u32.to_le_bytes());
    header[8..].copy_from_slice(&u32::try_from(frame.len())?.to_le_bytes());
    file.write_all(&header)?;
    file.write_all(frame)?;
    Ok(())
}

struct Job {
    data: Vec<u8>,
    frame: Sender<io::Result<Vec<u8>>>,
}

struct Compressors {
    jobs: SyncSender<Job>,
}

impl Compressors {
    fn spawn(threads: NonZero<usize>) -> Compressors {
        let (jobs, receiver) = mpsc::sync_channel::<Job>(1);
        let receiver = Arc::new(Mutex::new(receiver));
        for _ in 0..threads.get() {
            let receiver = Arc::clone(&receiver);
            thread::spawn(move || {
                loop {
                    let job = receiver.lock().expect("not poisoned").recv();
                    let Ok(job) = job else {
                        break;
                    };
                    // Receiver is gone if the export failed
                    let _ = job.frame.send(compress(&job.data));
                }
            });
        }
        Compressors { jobs }
    }

    fn compress(&self, data: Vec<u8>) -> anyhow::Result<Receiver<io::Result<Vec<u8>>>> {
        let (sender, frame) = mpsc::channel();
        self.jobs
            .send(Job {
                data,
                frame: sender,
            })
            .ok()
            .context("compressor threads died")?;
        Ok(frame)
    }
}

fn compress(data: &[u8]) -> io::Result<Vec<u8>> {
    let mut compressor = Compressor::new(COMPRESSION_LEVEL)?;
    compressor.set_parameter(CParameter::ChecksumFlag(true))?;
    let mut frame = compressor.compress(data)?;
    frame.shrink_to_fit();
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn test_frames() {
        let dir = TempDir::new().unwrap();
        let compressors = Compressors::spawn(NonZero::new(4).unwrap());
        let month: Month = "2026-11".parse().unwrap();
        let create = || PgnFile::create(dir.path(), LilaVariant::Atomic, month).unwrap();

        let mut file = create().unwrap();
        let mut expected = Vec::new();
        for i in 0..50 {
            let pgn = format!("{i} ").repeat(1000);
            expected.push(pgn.clone());
            file.push(&Chunk { pgn, games: 2 }, 1000, &compressors)
                .unwrap();
        }
        file.push(
            &Chunk {
                pgn: "end".to_owned(),
                games: 1,
            },
            1000,
            &compressors,
        )
        .unwrap();
        expected.push("end".to_owned());
        let target = file.target.clone();
        assert!(!target.exists());
        let counts = dir.path().join("atomic/counts.txt");
        fs::create_dir(dir.path().join("atomic")).unwrap();
        fs::write(
            &counts,
            "lichess_db_atomic_rated_2026-11.pgn.zst 7\n\
             lichess_db_atomic_rated_2026-10.pgn.zst 5\n",
        )
        .unwrap();
        assert_eq!(file.commit(&compressors).unwrap(), 101);
        assert_eq!(
            target,
            dir.path()
                .join("atomic/lichess_db_atomic_rated_2026-11.pgn.zst")
        );

        assert_eq!(
            fs::read_to_string(&counts).unwrap(),
            "lichess_db_atomic_rated_2026-10.pgn.zst 5\n\
             lichess_db_atomic_rated_2026-11.pgn.zst 101\n"
        );

        let bytes = fs::read(&target).unwrap();
        assert_eq!(
            zstd::decode_all(&bytes[..]).unwrap(),
            expected.concat().as_bytes()
        );

        let mut rest = &bytes[..];
        let mut frames = Vec::new();
        while !rest.is_empty() {
            let (header, tail) = rest.split_at(12);
            assert_eq!(header[..8], [0x50, 0x2a, 0x4d, 0x18, 4, 0, 0, 0]);
            let len = u32::from_le_bytes(header[8..].try_into().unwrap());
            let (frame, tail) = tail.split_at(len as usize);
            frames.push(String::from_utf8(zstd::decode_all(frame).unwrap()).unwrap());
            rest = tail;
        }
        assert_eq!(frames, expected);

        assert!(create().is_none());
    }
}
