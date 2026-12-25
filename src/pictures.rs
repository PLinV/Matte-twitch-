//! Thumbnails, box art, avatars and backdrops: fetched and decoded on
//! worker threads, made at the size they are shown (times the screen's
//! scale, since the software renderer scales by picking pixels), kept in
//! memory while the app runs, the last shown rather than the others. The
//! same picture at two sizes is two pictures.

use crate::later;
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Fetched at once, at most.
const WORKERS: usize = 4;
/// A picture larger than this is refused.
const LIMIT: u64 = 8 << 20;
/// Bytes of small pictures kept: 300 cards at 1080p, 75 at 4K. With the
/// backdrops (4 at 4K) and the window's own buffer, well under the
/// manifest's `memory_mib`.
const KEEP: usize = 96 << 20;
const KEEP_LARGE: usize = 76 << 20;
/// Heavier than this: a backdrop.
const LARGE: usize = 4 << 20;
/// How long before asking again for a picture that didn't come.
const RETRY: Duration = Duration::from_secs(30);
/// A live's preview changes at the same address: asked again past this.
const PREVIEW_AGE: Duration = Duration::from_secs(5 * 60);
/// In the addresses of the previews of lives.
const PREVIEW: &str = "/previews-ttv/";

/// What to fetch: its key, its address, its size in pixels.
type Job = (String, String, (u32, u32));

/// What the workers have to do, in order.
#[derive(Default)]
struct Queue {
    jobs: Mutex<VecDeque<Job>>,
    more: Condvar,
}

struct Kept {
    image: Image,
    bytes: usize,
    /// `Pictures::now` when it was last shown.
    shown: u64,
    came: Instant,
}

pub struct Pictures {
    /// `None` in headless runs: nothing is fetched.
    queue: Option<Arc<Queue>>,
    kept: HashMap<String, Kept>,
    /// Asked for and not come yet.
    asked: HashSet<String>,
    failed: HashMap<String, Instant>,
    /// Counts what is shown, to tell what wasn't for long.
    now: u64,
    scale: f32,
}

fn key(url: &str, size: (u32, u32)) -> String {
    format!("{}x{} {url}", size.0, size.1)
}

impl Pictures {
    pub fn new(fetch: bool) -> Pictures {
        let queue = fetch.then(|| {
            let queue = Arc::new(Queue::default());
            for i in 0..WORKERS {
                let queue = queue.clone();
                let _ = std::thread::Builder::new().name(format!("pictures-{i}")).spawn(move || work(&queue));
            }
            queue
        });
        Pictures { queue, kept: HashMap::new(), asked: HashSet::new(), failed: HashMap::new(), now: 0, scale: 1.0 }
    }

    /// The screen's scale (2 on a 4K screen).
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale.max(1.0);
    }

    /// Forget what was asked for and not begun: the screen changed, and
    /// asks again for what it shows, the most wanted first.
    pub fn start_over(&mut self) {
        if let Some(queue) = &self.queue {
            for (k, ..) in queue.jobs.lock().unwrap().drain(..) {
                self.asked.remove(&k);
            }
        }
    }

    /// The picture at `url` at `size` (logical pixels), if it came
    /// already; asked for if not. `App::picture_arrived` says when it
    /// comes.
    pub fn get(&mut self, url: &str, size: (u32, u32)) -> Option<Image> {
        if url.is_empty() {
            return None;
        }
        let k = key(url, size);
        self.now += 1;
        let (image, current) = match self.kept.get_mut(&k) {
            Some(p) => {
                p.shown = self.now;
                (Some(p.image.clone()), !url.contains(PREVIEW) || p.came.elapsed() < PREVIEW_AGE)
            }
            None => (None, false),
        };
        if !current {
            self.ask(k, url, size);
        }
        image
    }

    /// The picture if it came already, without asking for it: for what is
    /// far from the screen.
    pub fn peek(&self, url: &str, size: (u32, u32)) -> Option<Image> {
        self.kept.get(&key(url, size)).map(|p| p.image.clone())
    }

    fn ask(&mut self, k: String, url: &str, size: (u32, u32)) {
        let Some(queue) = &self.queue else { return };
        if self.failed.get(&k).is_some_and(|at| at.elapsed() < RETRY) || !self.asked.insert(k.clone()) {
            return;
        }
        let px = ((size.0 as f32 * self.scale) as u32, (size.1 as f32 * self.scale) as u32);
        queue.jobs.lock().unwrap().push_back((k, url.to_string(), px));
        queue.more.notify_one();
    }

    /// The answer for `k`: the picture, or that it didn't come.
    pub fn keep(&mut self, k: String, buffer: Option<SharedPixelBuffer<Rgba8Pixel>>) {
        self.asked.remove(&k);
        let Some(buffer) = buffer else {
            self.failed.retain(|_, at| at.elapsed() < RETRY);
            self.failed.insert(k, Instant::now());
            return;
        };
        self.failed.remove(&k);
        let large = self.store(k, buffer) > LARGE;
        let most = if large { KEEP_LARGE } else { KEEP };
        let alike = |p: &Kept| (p.bytes > LARGE) == large;
        let mut total: usize = self.kept.values().filter(|p| alike(p)).map(|p| p.bytes).sum();
        while total > most {
            let Some((k, bytes)) = self.kept.iter().filter(|(_, p)| alike(p)).min_by_key(|(_, p)| p.shown).map(|(k, p)| (k.clone(), p.bytes)) else { break };
            self.kept.remove(&k);
            total -= bytes;
        }
    }

    /// Keep a picture; how many bytes it takes.
    fn store(&mut self, k: String, buffer: SharedPixelBuffer<Rgba8Pixel>) -> usize {
        self.now += 1;
        let bytes = buffer.as_bytes().len();
        self.kept.insert(k, Kept { image: Image::from_rgba8(buffer), bytes, shown: self.now, came: Instant::now() });
        bytes
    }

    /// For headless runs: a picture made here, kept for the whole run.
    pub fn insert(&mut self, url: &str, size: (u32, u32), buffer: SharedPixelBuffer<Rgba8Pixel>) {
        self.store(key(url, size), buffer);
    }
}

fn work(queue: &Queue) {
    let http = matte_http::Client::default();
    loop {
        let (k, url, size) = {
            let mut jobs = queue.jobs.lock().unwrap();
            loop {
                match jobs.pop_front() {
                    Some(job) => break job,
                    None => jobs = queue.more.wait(jobs).unwrap(),
                }
            }
        };
        let buffer =
            http.get(&url, &Vec::new(), LIMIT).map_err(|e| e.to_string()).and_then(|b| image::load_from_memory(&b).map_err(|e| e.to_string())).map(|i| {
                let i = i.resize_to_fill(size.0.max(1), size.1.max(1), image::imageops::FilterType::Triangle).to_rgba8();
                SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(i.as_raw(), i.width(), i.height())
            });
        let buffer = match buffer {
            Ok(b) => Some(b),
            Err(e) => {
                log::info!("twitch: a picture didn't come: {e}");
                None
            }
        };
        later(move |a| {
            a.pictures.keep(k, buffer);
            a.picture_arrived();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture((w, h): (u32, u32)) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
        Some(SharedPixelBuffer::new(w, h))
    }

    /// Pictures whose queue nobody empties.
    fn idle() -> (Pictures, Arc<Queue>) {
        let queue = Arc::new(Queue::default());
        (Pictures { queue: Some(queue.clone()), ..Pictures::new(false) }, queue)
    }

    fn waiting(q: &Queue) -> Vec<String> {
        q.jobs.lock().unwrap().iter().map(|j| j.1.clone()).collect()
    }

    #[test]
    fn a_4k_screen_keeps_within_the_memory_an_app_has() {
        let mut p = Pictures::new(false);
        for i in 0..90 {
            p.keep(format!("card {i}"), picture((768, 432)));
        }
        for i in 0..6 {
            p.keep(format!("backdrop {i}"), picture((2880, 1620)));
        }
        let bytes: usize = p.kept.values().map(|p| p.bytes).sum();
        assert!(bytes <= KEEP + KEEP_LARGE);
        assert!(p.kept.keys().filter(|k| k.starts_with("card")).count() >= 70);
        assert_eq!(p.kept.keys().filter(|k| k.starts_with("backdrop")).count(), 4);
    }

    #[test]
    fn what_was_shown_last_stays() {
        let size = (1000, 1000);
        let mut p = Pictures::new(false);
        p.keep(key("first", size), picture(size));
        for i in 0..40 {
            assert!(p.get("first", size).is_some(), "shown each time: kept past {i}");
            p.keep(key(&i.to_string(), size), picture(size));
        }
        assert!(p.peek("0", size).is_none());
    }

    #[test]
    fn what_the_screen_shows_now_is_asked_first() {
        let (mut p, q) = idle();
        for url in ["a", "b", "c"] {
            assert!(p.get(url, (1, 1)).is_none());
        }
        p.start_over();
        for url in ["backdrop", "c", "c"] {
            p.get(url, (1, 1));
        }
        assert_eq!(waiting(&q), ["backdrop", "c"]);
    }

    #[test]
    fn a_picture_that_did_not_come_is_asked_again_later() {
        let (mut p, q) = idle();
        p.get("a", (1, 1));
        q.jobs.lock().unwrap().clear();
        p.keep(key("a", (1, 1)), None);
        p.get("a", (1, 1));
        assert!(waiting(&q).is_empty(), "not at once");
        *p.failed.get_mut(&key("a", (1, 1))).unwrap() -= RETRY;
        p.get("a", (1, 1));
        assert_eq!(waiting(&q), ["a"]);
    }

    #[test]
    fn the_preview_of_a_live_is_shown_while_a_newer_one_is_asked() {
        let (mut p, q) = idle();
        let (live, video) = ("https://x/previews-ttv/live_user_a.jpg", "https://x/video.jpg");
        for url in [live, video] {
            p.insert(url, (1, 1), picture((1, 1)).unwrap());
            p.kept.get_mut(&key(url, (1, 1))).unwrap().came -= PREVIEW_AGE;
            assert!(p.get(url, (1, 1)).is_some());
        }
        assert_eq!(waiting(&q), [live]);
    }
}
