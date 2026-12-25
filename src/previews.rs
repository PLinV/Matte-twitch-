//! What the player shows of a video besides its picture: its games as
//! chapters, and what it looks like where the viewer moves the playhead.
//! It comes from Twitch while the video's address is being asked for.

use crate::twitch::{Storyboard, Twitch};
use matte_sdk::player::{Chapter, Trickplay};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// Matte refuses a larger picture, and more files than this.
const SHEET_LIMIT: u64 = 4 << 20;
const SHEETS: usize = 16;
const PREFIX: &str = "preview-";

#[derive(Debug, Default)]
pub struct Extras {
    pub chapters: Vec<Chapter>,
    pub previews: Vec<Trickplay>,
}

/// Fetch them for video `id`, the sheets of pictures kept in `dir`: the
/// chapters come first, then both.
pub fn fetch(twitch: &Twitch, id: &str, dir: Option<PathBuf>) -> Receiver<Extras> {
    let (tx, rx) = channel();
    let (twitch, id) = (twitch.clone(), id.to_string());
    std::thread::spawn(move || {
        let (games, board) = match twitch.moments(&id) {
            Ok(m) => m,
            Err(e) => return log::warn!("twitch: a video's games: {e}"),
        };
        let chapters = chapters(games);
        let _ = tx.send(Extras { chapters: chapters.clone(), previews: Vec::new() });
        let Some(dir) = dir.filter(|_| !board.is_empty()) else { return };
        if let Some(previews) = twitch.storyboard(&board).and_then(|b| download(&twitch, &b, &id, &dir)) {
            let _ = tx.send(Extras { chapters, previews });
        }
    });
    rx
}

/// What came within `patience`: the video doesn't wait longer for it.
pub fn wait(rx: &Receiver<Extras>, patience: Duration) -> Extras {
    let end = Instant::now() + patience;
    let mut last = Extras::default();
    while let Ok(e) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
        last = e;
    }
    last
}

/// None for a video of a single game.
fn chapters(games: Vec<(String, i64)>) -> Vec<Chapter> {
    if games.len() < 2 {
        return Vec::new();
    }
    games.into_iter().take(matte_sdk::player::MAX_CHAPTERS).map(|(title, start_ms)| Chapter { title: (!title.is_empty()).then_some(title), start_ms }).collect()
}

/// Every sheet, or nothing: the last picture would stand for what misses.
fn download(twitch: &Twitch, board: &Storyboard, id: &str, dir: &Path) -> Option<Vec<Trickplay>> {
    if board.sheets.len() > SHEETS {
        return None;
    }
    let ours = format!("{PREFIX}{id}-");
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with(PREFIX) && !name.starts_with(&ours) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let paths: Vec<PathBuf> = (0..board.sheets.len()).map(|i| dir.join(format!("{ours}{i}.jpg"))).collect();
    std::thread::scope(|s| {
        let all: Vec<_> = board
            .sheets
            .iter()
            .zip(&paths)
            .map(|(url, path)| s.spawn(move || twitch.picture(url, SHEET_LIMIT).is_some_and(|b| crate::files::write(path, &b).is_ok())))
            .collect();
        all.into_iter().all(|t| t.join().unwrap_or(false))
    })
    .then(|| tiles(board, &paths))
}

fn tiles(board: &Storyboard, sheets: &[PathBuf]) -> Vec<Trickplay> {
    let (each, (w, h)) = (board.cols * board.rows, board.size);
    (0..board.count.min(each * sheets.len() as u64).min(matte_sdk::player::MAX_TRICKPLAY as u64))
        .map(|i| {
            let at = i % each;
            Trickplay {
                start_ms: (i * board.interval_ms) as i64,
                picture: sheets[(i / each) as usize].to_string_lossy().into_owned(),
                crop: Some([at % board.cols * w, at / board.cols * h, w, h].map(|n| n as i64).to_vec()),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_moment_has_its_tile_of_its_sheet() {
        let board = Storyboard { sheets: vec!["a".into(), "b".into()], cols: 5, rows: 2, size: (220, 124), count: 13, interval_ms: 1500 };
        let t = tiles(&board, &["/cache/0.jpg".into(), "/cache/1.jpg".into()]);
        assert_eq!(t.len(), 13);
        assert_eq!((t[0].start_ms, t[0].picture.as_str(), t[0].crop.clone()), (0, "/cache/0.jpg", Some(vec![0, 0, 220, 124])));
        assert_eq!((t[7].start_ms, t[7].picture.as_str(), t[7].crop.clone()), (10_500, "/cache/0.jpg", Some(vec![440, 124, 220, 124])));
        assert_eq!((t[12].picture.as_str(), t[12].crop.clone()), ("/cache/1.jpg", Some(vec![440, 0, 220, 124])));
        assert_eq!(tiles(&board, &["/cache/0.jpg".into()]).len(), 10, "no picture past the sheets there are");
    }

    #[test]
    fn a_video_of_one_game_has_no_chapters() {
        assert!(chapters(vec![("Celeste".into(), 0)]).is_empty());
        let c = chapters(vec![("Celeste".into(), 0), (String::new(), 60_000)]);
        assert_eq!((c[0].title.as_deref(), c[1].title.as_deref(), c[1].start_ms), (Some("Celeste"), None, 60_000));
    }

    #[test]
    fn a_video_does_not_wait_for_what_is_late() {
        let (tx, rx) = channel();
        let extras = |n: usize| Extras { chapters: vec![Chapter { title: None, start_ms: 0 }; n], previews: Vec::new() };
        tx.send(extras(1)).unwrap();
        tx.send(extras(2)).unwrap();
        let t = Instant::now();
        assert_eq!(wait(&rx, Duration::from_millis(50)).chapters.len(), 2, "the latest that came");
        assert!(t.elapsed() < Duration::from_secs(5));
        drop(tx);
        assert!(wait(&rx, Duration::from_secs(60)).chapters.is_empty(), "nothing more comes");
    }
}
