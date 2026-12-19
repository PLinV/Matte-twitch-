//! Runs without Matte, for screenshots and tests:
//!
//! ```sh
//! matte-twitch --headless --page live --shot shots/live.png
//! ```
//!
//! The window is drawn once by Slint's software renderer at 1920x1080,
//! with made-up channels (never real ones, nothing reaches Twitch), and
//! written as a PNG. `--page` is `home`, `home-empty`, `live`, `games`,
//! `search`, `channel` or `game`; `--focus buttons` or `--focus grid`
//! moves the focus there from where a page starts.

use crate::twitch::{Channel, ChannelPage, Game, Stream, Video};
use crate::{App, Content, Place, TwitchWindow};
use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use slint::{ComponentHandle, PhysicalSize, PlatformError, Rgba8Pixel, SharedPixelBuffer};
use std::rc::Rc;

const SIZE: (u32, u32) = (1920, 1080);

pub struct Run {
    pub page: String,
    pub shot: String,
    pub focus: String,
}

/// `--headless` and what to draw, if the program was run so.
pub fn args() -> Option<Run> {
    let args: Vec<String> = std::env::args().collect();
    if !args.iter().any(|a| a == "--headless") {
        return None;
    }
    let value = |name: &str, default: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned().unwrap_or_else(|| default.to_string());
    Some(Run { page: value("--page", "home"), shot: value("--shot", "shot.png"), focus: value("--focus", "") })
}

thread_local! {
    static WINDOW: Rc<MinimalSoftwareWindow> = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
}

struct Headless;

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(WINDOW.with(|w| w.clone()))
    }
}

pub fn install() {
    slint::platform::set_platform(Box::new(Headless)).expect("the only Slint platform");
    WINDOW.with(|w| w.set_size(PhysicalSize::new(SIZE.0, SIZE.1)));
}

/// A plain picture standing for a thumbnail: a soft gradient of `hue`.
fn picture(app: &mut App, url: &str, (w, h): (u32, u32), hue: u8) {
    let mut b = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let (r0, g0, b0) = match hue % 6 {
        0 => (0x5a, 0x2d, 0xb8),
        1 => (0x1f, 0x6f, 0x8b),
        2 => (0x9b, 0x3d, 0x2f),
        3 => (0x2f, 0x7d, 0x4a),
        4 => (0x8a, 0x6a, 0x1f),
        _ => (0x6b, 0x2a, 0x6e),
    };
    for (i, px) in b.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i as u32 % w) as f32 / w as f32, (i as u32 / w) as f32 / h as f32);
        let k = 0.55 + 0.45 * (1.0 - (x * 0.6 + y * 0.4));
        *px = Rgba8Pixel { r: (r0 as f32 * k) as u8, g: (g0 as f32 * k) as u8, b: (b0 as f32 * k) as u8, a: 255 };
    }
    app.pictures.insert(url, b);
}

fn streams(app: &mut App) -> Vec<Stream> {
    let names = [
        ("Lumen", "Speedrun du jeudi, record en vue", "Celeste", 48_200),
        ("Atelier_Pixel", "On construit une ville entière", "Minecraft", 21_340),
        ("NoctaGames", "Ranked jusqu'au bout de la nuit", "League of Legends", 18_900),
        ("Cafe_Causerie", "On discute de tout et de rien", "Just Chatting", 12_450),
        ("Ruban", "Première découverte, sans spoil", "Hollow Knight", 9_870),
        ("Mistral", "Tournoi entre amis", "Rocket League", 6_120),
        ("Orbe", "Musique en direct, vos demandes", "Music", 3_405),
        ("Kestrel", "Course de nuit", "Trackmania", 1_980),
    ];
    names
        .iter()
        .enumerate()
        .map(|(i, (n, t, g, v))| {
            let thumb = format!("demo://thumb/{i}");
            picture(app, &thumb, crate::WIDE_PICTURE, i as u8);
            Stream {
                login: n.to_lowercase(),
                name: n.to_string(),
                title: t.to_string(),
                game: g.to_string(),
                viewers: *v,
                thumbnail: thumb,
                avatar: String::new(),
            }
        })
        .collect()
}

fn games(app: &mut App) -> Vec<Game> {
    let names = [
        "Just Chatting",
        "League of Legends",
        "Minecraft",
        "Grand Theft Auto V",
        "Valorant",
        "Counter-Strike",
        "Fortnite",
        "Rocket League",
        "Celeste",
        "Trackmania",
        "Music",
        "Hollow Knight",
        "Chess",
        "Art",
    ];
    names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let art = format!("demo://art/{i}");
            if i % 5 != 4 {
                picture(app, &art, crate::TALL_PICTURE, i as u8);
            }
            Game { name: n.to_string(), display: n.to_string(), viewers: 300_000 / (i as u64 + 1), box_art: art }
        })
        .collect()
}

fn channel(app: &mut App) -> ChannelPage {
    picture(app, "demo://avatar", crate::AVATAR, 0);
    let videos = (0..6)
        .map(|i| {
            let t = format!("demo://video/{i}");
            picture(app, &t, crate::WIDE_PICTURE, i as u8 + 2);
            Video {
                id: i.to_string(),
                title: format!("Speedrun du {} décembre", 17 - i),
                game: "Celeste".into(),
                seconds: 3600 * 3 + 600 * i as u64,
                views: 12_000,
                published: format!("2026-12-{:02}T20:00:00Z", 17 - i),
                thumbnail: t,
            }
        })
        .collect();
    let live = streams(app).into_iter().next();
    ChannelPage {
        channel: Channel {
            login: "lumen".into(),
            name: "Lumen".into(),
            description: "Des speedruns tous les soirs, des jeux indés le week-end.".into(),
            avatar: "demo://avatar".into(),
            followers: 412_000,
            live,
        },
        videos,
    }
}

/// Put the asked page on screen, with made-up content.
pub fn stage(app: &mut App, run: &Run) {
    app.go_home();
    let home = if run.page == "home-empty" {
        Vec::new()
    } else {
        let mut c: Vec<Channel> = streams(app)
            .into_iter()
            .take(3)
            .enumerate()
            .map(|(i, s)| {
                let a = format!("demo://avatar/live/{i}");
                picture(app, &a, crate::AVATAR, i as u8 + 1);
                Channel { login: s.login.clone(), name: s.name.clone(), avatar: a, live: Some(s), ..Default::default() }
            })
            .collect();
        for (i, n) in ["Brume", "Zephyr"].iter().enumerate() {
            let a = format!("demo://avatar/{i}");
            if i == 0 {
                picture(app, &a, crate::AVATAR, i as u8 + 4);
            }
            c.push(Channel { login: n.to_lowercase(), name: n.to_string(), avatar: a, followers: 8_400, ..Default::default() });
        }
        c
    };
    let serial = app.top().serial;
    app.loaded(serial, Content::Channels(home));
    let place = match run.page.as_str() {
        "live" => Some(Place::Live),
        "games" => Some(Place::Games),
        "search" => Some(Place::Search),
        "channel" => Some(Place::Channel { login: "lumen".into() }),
        "game" => Some(Place::Game { name: "Celeste".into(), display: "Celeste".into() }),
        _ => None,
    };
    if let Some(place) = place {
        if place == Place::Search {
            app.query = "lumen".into();
        }
        app.push(place);
        let content = match &app.top().place {
            Place::Live | Place::Game { .. } => Content::Streams(streams(app)),
            Place::Games => Content::Games(games(app)),
            Place::Search => Content::Channels(vec![channel(app).channel]),
            _ => Content::Channel(channel(app)),
        };
        let serial = app.top().serial;
        app.loaded(serial, content);
    }
    match run.focus.as_str() {
        "buttons" => app.action(if app.top().place == Place::Home { "down" } else { "up" }),
        "grid" if !matches!(app.top().place, Place::Home) => app.action("down"),
        _ => {}
    }
    app.show();
}

/// Draw the window once and write it to `path`.
pub fn shoot(ui: &TwitchWindow, path: &str) {
    let _ = ui.window();
    let (w, h) = SIZE;
    let mut pixels = vec![PremultipliedRgbaColor::default(); (w * h) as usize];
    // Twice, a moment apart: the page's entrance has run its course.
    for _ in 0..2 {
        std::thread::sleep(std::time::Duration::from_millis(400));
        slint::platform::update_timers_and_animations();
        WINDOW.with(|win| {
            win.request_redraw();
            win.draw_if_needed(|r| {
                r.render(&mut pixels, w as usize);
            });
        });
    }
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.red, p.green, p.blue, 255]).collect();
    if let Some(dir) = std::path::Path::new(path).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match image::RgbaImage::from_raw(w, h, bytes) {
        Some(img) => match img.save(path) {
            Ok(()) => println!("{path}"),
            Err(e) => eprintln!("writing {path}: {e}"),
        },
        None => eprintln!("no frame"),
    }
}
