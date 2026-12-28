//! Runs without Matte, for screenshots and tests:
//!
//! ```sh
//! matte-twitch --headless --page live --shot shots/live.png
//! ```
//!
//! The window is drawn once by Slint's software renderer at 1920x1080,
//! with made-up channels (never real ones, nothing reaches Twitch), and
//! written as a PNG. `--page` is `home`, `home-empty`, `live`, `games`,
//! `game`, `search`, `search-empty`, `channel`, `channel-long` (a title and a
//! description too long for their place), `channel-offline`,
//! `channel-missing` (one Twitch doesn't know), `resume`, `home-failed`,
//! `failed` or `starting`; `--keys down,right` presses those keys first.
//! `MATTE_LANGUAGE=fr` draws it in French.

use crate::lang::tr;
use crate::twitch::{self, Channel, ChannelPage, Clip, Game, Stream, Video};
use crate::{App, Content, Item, Place, Row, TwitchWindow};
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
    Some(Run { page: value("--page", "home"), shot: value("--shot", "shot.png"), focus: value("--keys", "") })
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
    app.pictures.insert(url, (w, h), b);
}

/// A made-up thumbnail at the sizes it is shown at: a card, a backdrop.
fn thumb(app: &mut App, url: &str, hue: u8) {
    picture(app, url, crate::WIDE_PICTURE, hue);
    picture(app, url, crate::BACKDROP, hue);
}

fn avatar(app: &mut App, url: &str, hue: u8) {
    for size in [crate::CIRCLE, crate::HERO_AVATAR, crate::CARD_AVATAR] {
        picture(app, url, size, hue);
    }
}

/// Their channel, their title in English and in French, their category and
/// their viewers.
const STREAMS: [(&str, &str, &str, &str, u64); 10] = [
    ("Lumen", "Thursday speedrun: world record in sight", "Speedrun du jeudi : record du monde en vue", "Celeste", 48_200),
    ("Atelier_Pixel", "Building a whole city, day 12", "On construit une ville entière, jour 12", "Minecraft", 21_340),
    ("NoctaGames", "Ranked all night long", "Ranked jusqu'au bout de la nuit", "League of Legends", 18_900),
    ("Cafe_Causerie", "Talking about everything and nothing", "On discute de tout et de rien", "Just Chatting", 12_450),
    ("Ruban", "First playthrough, no spoilers", "Première découverte, sans spoil", "Hollow Knight", 9_870),
    ("Mistral", "Tournament with friends", "Tournoi entre amis", "Rocket League", 6_120),
    ("Orbe", "Live music, your requests", "Musique en direct, vos demandes", "Music", 3_405),
    ("Kestrel", "Night race", "Course de nuit", "Trackmania", 1_980),
    ("Sillage", "Chill and indie finds", "Chill et découvertes indés", "Just Chatting", 1_204),
    ("Pavot", "Live digital painting", "Peinture numérique en direct", "Art", 870),
];

fn streams(app: &mut App, skip: usize) -> Vec<Stream> {
    STREAMS
        .iter()
        .enumerate()
        .cycle()
        .skip(skip)
        .take(STREAMS.len())
        .map(|(i, (n, english, french, g, v))| {
            let (thumbnail, avatar_url) = (format!("demo://thumb/{i}"), format!("demo://avatar/{i}"));
            thumb(app, &thumbnail, i as u8);
            avatar(app, &avatar_url, i as u8 + 3);
            Stream {
                login: n.to_lowercase(),
                name: n.to_string(),
                title: tr(*english, *french).into(),
                game: g.to_string(),
                viewers: *v,
                thumbnail,
                avatar: avatar_url,
                started: String::new(),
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
        "Dota 2",
        "Apex Legends",
        "Hades II",
        "Balatro",
    ];
    names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let art = format!("demo://art/{i}");
            if i % 7 != 4 {
                picture(app, &art, crate::TALL_PICTURE, i as u8);
                picture(app, &art, crate::POSTER, i as u8);
            }
            Game { name: n.to_string(), display: n.to_string(), viewers: 300_000 / (i as u64 + 1), box_art: art }
        })
        .collect()
}

fn channel(app: &mut App, live: bool, long: bool) -> ChannelPage {
    let videos = (0..8)
        .map(|i| {
            let t = format!("demo://video/{i}");
            thumb(app, &t, i as u8 + 2);
            Video {
                id: i.to_string(),
                title: tr(format!("{} December speedrun", 17 - i), format!("Speedrun du {} décembre", 17 - i)),
                game: "Celeste".into(),
                seconds: 3600 * 3 + 600 * i as u64,
                views: 12_000 - 900 * i as u64,
                published: format!("2026-12-{:02}T20:00:00Z", 17 - i),
                thumbnail: t,
                channel: "Lumen".into(),
                avatar: "demo://avatar/0".into(),
            }
        })
        .collect();
    let clips = [
        tr("The impossible jump", "Le saut impossible"),
        tr("Laughing at the worst moment", "Fou rire au pire moment"),
        tr("Record beaten by a tenth", "Record battu d'un dixième"),
        tr("The cat takes the controller", "Le chat prend la manette"),
    ]
    .iter()
    .enumerate()
    .map(|(i, title)| {
        let t = format!("demo://clip/{i}");
        thumb(app, &t, i as u8 + 1);
        Clip {
            slug: i.to_string(),
            title: title.to_string(),
            game: "Celeste".into(),
            seconds: 28 + 7 * i as u64,
            views: 8_400 / (i as u64 + 1),
            created: format!("2026-12-{:02}T21:00:00Z", 16 - i),
            thumbnail: t,
            channel: "Lumen".into(),
            avatar: "demo://avatar/0".into(),
        }
    })
    .collect();
    let mut stream = streams(app, 0).into_iter().next().filter(|_| live);
    let mut description = tr("Speedruns every evening, indie games at the weekend.", "Des speedruns tous les soirs, des jeux indés le week-end.").to_string();
    if long {
        if let Some(s) = stream.as_mut() {
            s.title = tr(
                "100,000 RAISED FOR CHARITY  DAY 13 OF THE MARATHON  50% OF THE GAME  WE FINISH IT TOMORROW - Celeste #13",
                "100 000 RÉCOLTÉS POUR L'ASSO  JOUR 13 DU MARATHON  50 % DU JEU  DEMAIN ON LE FINIT - Celeste #13",
            )
            .into();
        }
        description = tr(
            "Hi, I'm Lumen, I do speedruns every evening and indie games at the weekend. Come and say hello, it's nice here, and we talk about everything.",
            "Salut, moi c'est Lumen, je fais des speedruns tous les soirs et des jeux indés le week-end. Viens dire bonjour, on est bien ici, et on parle de tout.",
        )
        .into();
    }
    ChannelPage {
        channel: Channel {
            login: "lumen".into(),
            name: "Lumen".into(),
            description,
            avatar: "demo://avatar/0".into(),
            followers: 412_000,
            live: stream,
            missing: false,
        },
        videos,
        clips,
        next: None,
    }
}

/// Put the asked page on screen, with made-up content.
pub fn stage(app: &mut App, run: &Run) {
    if run.page != "home-empty" {
        app.positions = [("0", 7_800_000), ("4", 2_100_000), ("2", 9_000_000)].map(|(id, ms)| (id.to_string(), ms)).to_vec();
    }
    app.go_home();
    let home = if run.page == "home-empty" {
        Vec::new()
    } else {
        let mut c: Vec<Channel> = streams(app, 0)
            .into_iter()
            .take(3)
            .map(|s| Channel { login: s.login.clone(), name: s.name.clone(), avatar: s.avatar.clone(), live: Some(s), ..Default::default() })
            .collect();
        for (i, n) in ["Brume", "Zephyr"].iter().enumerate() {
            let a = format!("demo://avatar/off/{i}");
            if i == 0 {
                avatar(app, &a, i as u8 + 4);
            }
            c.push(Channel { login: n.to_lowercase(), name: n.to_string(), avatar: a, followers: 8_400, missing: i == 1, ..Default::default() });
        }
        c
    };
    let asked = app.top().asked;
    let failed = || Content::Failed(crate::sentence(&twitch::Error::Http(matte_http::Error::Network(String::new())).to_string()));
    app.loaded(asked, if run.page == "home-failed" { failed() } else { Content::Home(home) });
    let place = match run.page.as_str() {
        "live" => Some(Place::Live),
        "games" => Some(Place::Games),
        "search" | "search-empty" => Some(Place::Search),
        "channel" | "channel-long" | "channel-offline" => Some(Place::Channel { login: "lumen".into() }),
        "channel-missing" => Some(Place::Channel { login: "zephyr".into() }),
        "resume" => Some(Place::Resume),
        "failed" => Some(Place::Live),
        "starting" => Some(Place::Channel { login: "lumen".into() }),
        "game" => Some(Place::Game { name: "Celeste".into(), display: "Celeste".into() }),
        _ => None,
    };
    if let Some(place) = place {
        if run.page == "search" {
            app.query = "lu".into();
        }
        app.push(place);
        if run.page == "search-empty" {
            for step in run.focus.split(',').filter(|s| !s.is_empty()) {
                app.action(step);
            }
            app.show();
            return;
        }
        let lives = |s: Vec<Stream>| s.into_iter().map(Item::Live).collect::<Vec<_>>();
        let content = match &app.top().place {
            _ if run.page == "failed" => failed(),
            _ if run.page == "channel-missing" => {
                app.follows.toggle("zephyr");
                Content::Missing
            }
            Place::Live => Content::Rows(vec![
                Row { title: tr("Top streams right now", "Le top en ce moment").into(), items: lives(streams(app, 0)) },
                Row { title: "Just Chatting".into(), items: lives(streams(app, 3)) },
                Row { title: "League of Legends".into(), items: lives(streams(app, 6)) },
            ]),
            Place::Game { .. } => Content::Rows(vec![
                Row { title: tr("Most watched", "Les plus regardés").into(), items: lives(streams(app, 0)) },
                Row { title: tr("Worth a look", "À découvrir").into(), items: lives(streams(app, 5)) },
            ]),
            Place::Games => {
                let g = games(app);
                Content::Rows(vec![
                    Row { title: tr("Most watched", "Les plus regardées").into(), items: g[..9].iter().cloned().map(Item::Game).collect() },
                    Row { title: tr("Also popular", "Populaires aussi").into(), items: g[9..].iter().cloned().map(Item::Game).collect() },
                ])
            }
            Place::Resume => {
                let videos = channel(app, false, false).videos;
                let begun = ["2", "4", "0"].iter().filter_map(|id| videos.iter().find(|v| v.id == *id).cloned().map(Item::Video)).collect();
                Content::Rows(vec![Row { title: tr("Continue watching", "Reprendre la lecture").into(), items: begun }])
            }
            Place::Search => {
                let live = channel(app, true, false).channel;
                let a = "demo://avatar/off/0".to_string();
                avatar(app, &a, 4);
                let off = Channel {
                    login: "lucie_art".into(),
                    name: "Lucie_Art".into(),
                    avatar: a,
                    followers: 23_000,
                    description: tr("Drawing and painting.", "Dessin et peinture.").into(),
                    ..Default::default()
                };
                let off2 = Channel { login: "lune".into(), name: "Lune".into(), followers: 1_200, ..Default::default() };
                Content::Rows(vec![
                    Row { title: tr("Live now", "En direct").into(), items: vec![Item::Channel(live)] },
                    Row { title: tr("Channels", "Chaînes").into(), items: vec![Item::Channel(off), Item::Channel(off2)] },
                    Row { title: tr("Categories", "Catégories").into(), items: games(app).into_iter().skip(10).take(3).map(Item::Game).collect() },
                ])
            }
            _ => Content::Channel(channel(app, run.page != "channel-offline", run.page == "channel-long")),
        };
        let asked = app.top().asked;
        app.loaded(asked, content);
        if run.page == "starting" {
            app.starting = Some((0, tr("Starting Lumen's stream...", "Lancement du live de Lumen...").into()));
        }
    }
    for step in run.focus.split(',').filter(|s| !s.is_empty()) {
        app.action(step);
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
