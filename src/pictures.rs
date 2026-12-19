//! Thumbnails, box art and avatars: fetched and decoded on worker threads,
//! made at the size they are shown (times the screen's scale, since the
//! software renderer scales by picking pixels), kept in memory while the
//! app runs.

use crate::later;
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

/// Fetched at once, at most.
const WORKERS: usize = 4;
/// A picture larger than this is refused.
const LIMIT: u64 = 4 << 20;
/// Pictures kept; past it the oldest go.
const KEEP: usize = 300;

type Job = (String, (u32, u32));

pub struct Pictures {
    /// `None` in headless runs: nothing is fetched.
    jobs: Option<Sender<Job>>,
    kept: HashMap<String, Image>,
    order: Vec<String>,
    asked: HashSet<String>,
    scale: f32,
}

impl Pictures {
    pub fn new(fetch: bool) -> Pictures {
        let jobs = fetch.then(|| {
            let (tx, rx) = channel::<Job>();
            let rx = Arc::new(Mutex::new(rx));
            for i in 0..WORKERS {
                let rx = rx.clone();
                let _ = std::thread::Builder::new().name(format!("pictures-{i}")).spawn(move || work(rx));
            }
            tx
        });
        Pictures { jobs, kept: HashMap::new(), order: Vec::new(), asked: HashSet::new(), scale: 1.0 }
    }

    /// The screen's scale (2 on a 4K screen).
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale.max(1.0);
    }

    /// The picture at `url`, if it came already; asked for if not, at
    /// `size` (logical pixels). `App::picture_arrived` says when it comes.
    pub fn get(&mut self, url: &str, size: (u32, u32)) -> Option<Image> {
        if let Some(i) = self.kept.get(url) {
            return Some(i.clone());
        }
        if self.asked.insert(url.to_string()) {
            if let Some(jobs) = &self.jobs {
                let px = ((size.0 as f32 * self.scale) as u32, (size.1 as f32 * self.scale) as u32);
                let _ = jobs.send((url.to_string(), px));
            }
        }
        None
    }

    fn keep(&mut self, url: String, buffer: Option<SharedPixelBuffer<Rgba8Pixel>>) {
        let Some(buffer) = buffer else { return }; // failed: not asked again this run
        if self.order.len() >= KEEP {
            let old = self.order.remove(0);
            self.kept.remove(&old);
            self.asked.remove(&old);
        }
        self.order.push(url.clone());
        self.kept.insert(url, Image::from_rgba8(buffer));
    }

    /// For headless runs: a picture made here, kept as if fetched.
    pub fn insert(&mut self, url: &str, buffer: SharedPixelBuffer<Rgba8Pixel>) {
        self.keep(url.to_string(), Some(buffer));
    }
}

fn work(rx: Arc<Mutex<Receiver<Job>>>) {
    let http = matte_http::Client::default();
    loop {
        let job = rx.lock().ok().and_then(|r| r.recv().ok());
        let Some((url, size)) = job else { return };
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
            a.pictures.keep(url, buffer);
            a.picture_arrived();
        });
    }
}
