//! Twitch for Matte: the channels the viewer follows, the most watched
//! lives, the categories and the channels' past broadcasts, played with
//! the system's player.
//!
//! One window (ui/main.slint). Home shows the followed channels as big
//! circles and three pills (Popular lives, Categories, Search), in the
//! spirit of the Jellyfin app's "Who's watching?". Every other page
//! browses: rows of cards, and what has the focus big at the top (the
//! hero). Pages are pushed on a stack over Home; Back goes down it. The
//! focus lives here and goes to the UI as properties. Everything that
//! reaches Twitch runs on a thread of its own; its answer comes back to
//! the UI thread with `slint::invoke_from_event_loop`.

mod follows;
mod fonts;
mod headless;
mod pictures;
mod platform;
mod twitch;

use follows::Follows;
use matte_sdk::Event;
use pictures::Pictures;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use twitch::{Channel, ChannelPage, Game, Quality, Stream, Twitch, Video};

slint::include_modules!();

/// The app's folder in its container: kept until it is removed.
const DATA: &str = "/data";
/// Where the chosen quality is kept, in `DATA`.
const QUALITY_FILE: &str = "quality";
/// Where each video was left, in `DATA`: "id milliseconds" lines.
const POSITIONS_FILE: &str = "positions";
/// So many videos are remembered, the last watched.
const POSITIONS_KEPT: usize = 200;
/// A video left this close to its start or its end starts from its start.
const RESUME_MARGIN_MS: i64 = 30_000;
/// On-screen sizes, in logical pixels, of what pictures are made for
/// (ui/main.slint's `Layout` and `Circle`).
pub const WIDE_PICTURE: (u32, u32) = (384, 216);
pub const TALL_PICTURE: (u32, u32) = (200, 267);
pub const CARD_AVATAR: (u32, u32) = (134, 134);
pub const CIRCLE: (u32, u32) = (180, 180);
pub const BACKDROP: (u32, u32) = (1440, 810);
pub const POSTER: (u32, u32) = (300, 400);
pub const HERO_AVATAR: (u32, u32) = (48, 48);
/// From one row's top to the next's: its title, its cards, their names,
/// the gap.
const WIDE_ROW: f32 = 58.0 + 216.0 + 70.0 + 26.0;
const TALL_ROW: f32 = 58.0 + 267.0 + 70.0 + 26.0;
/// How many lives each row of a page asks for.
const ROW: usize = 16;

#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    /// The followed channels, and the way to everything else.
    Home,
    /// The most watched lives, and those of the top categories.
    Live,
    Games,
    Search,
    Game {
        name: String,
        display: String,
    },
    Channel {
        login: String,
    },
}

/// Something a row shows.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Live(Stream),
    Game(Game),
    Channel(Channel),
    Video(Video),
}

/// A row of a page, as it came from Twitch.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub title: String,
    pub items: Vec<Item>,
}

/// What a page has to show.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Loading,
    Failed(String),
    /// Search before anything was typed.
    Nothing,
    Home(Vec<Channel>),
    Rows(Vec<Row>),
    Channel(ChannelPage),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Zone {
    /// The search field: top right, or the search page's own.
    Search,
    Buttons,
    /// The cards; Home's circles.
    Rows,
}

#[derive(Debug, Clone)]
pub struct Page {
    pub place: Place,
    pub content: Content,
    /// Tells this page's answers from an older page's.
    serial: u64,
    zone: Zone,
    button: usize,
    row: usize,
    /// The card each row's focus is (or was last) on.
    cols: Vec<usize>,
}

impl Page {
    fn col(&self) -> usize {
        self.cols.get(self.row).copied().unwrap_or(0)
    }
}

/// What a card or a button does.
#[derive(Debug, Clone, PartialEq)]
enum Target {
    Item(Item),
    Watch(Stream),
    Follow(String),
    /// The next quality, for every live and video.
    Quality,
    Open(Place),
    /// Home's "Add a channel" and "Search": Search, with the keyboard up.
    Add,
}

pub struct App {
    sdk: Option<&'static matte_sdk::App>,
    ui: slint::Weak<TwitchWindow>,
    twitch: Twitch,
    follows: Follows,
    quality: Quality,
    /// A live or a video is being asked for: another press does nothing.
    starting: bool,
    /// Where videos were left (id, ms), the last watched last.
    positions: Vec<(String, i64)>,
    /// The video playing: its id and the address the player was given.
    playing: Option<(String, String)>,
    /// When `positions` was last written.
    positions_saved: std::time::Instant,
    pictures: Pictures,
    stack: Vec<Page>,
    query: String,
    serial: u64,
    m_buttons: Rc<VecModel<PageButton>>,
    m_cards: Rc<VecModel<Card>>,
    m_shelves: Rc<VecModel<Shelf>>,
    /// Each shown row's cards, refreshed in place.
    m_rows: Vec<Rc<VecModel<Card>>>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Run `f` on the app (UI thread).
pub fn with(f: impl FnOnce(&mut App)) {
    APP.with(|a| {
        if let Some(app) = a.borrow_mut().as_mut() {
            f(app)
        }
    });
}

/// Run `f` on the app, from any thread.
pub fn later(f: impl FnOnce(&mut App) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || with(f));
}

fn main() {
    logger::init();
    let headless = headless::args();
    let sdk = match &headless {
        Some(_) => {
            headless::install();
            None
        }
        None => match matte_sdk::App::connect() {
            Ok(sdk) => {
                let sdk: &'static matte_sdk::App = Box::leak(Box::new(sdk));
                platform::install(sdk);
                Some(sdk)
            }
            Err(e) => {
                log::error!("not started by Matte (run it from Home, or with --headless): {e}");
                std::process::exit(2);
            }
        },
    };
    fonts::load();
    let ui = TwitchWindow::new().expect("window");
    ui.set_reduce_motion(false);
    let m_buttons = Rc::new(VecModel::default());
    let m_cards = Rc::new(VecModel::default());
    let m_shelves = Rc::new(VecModel::default());
    ui.set_buttons(ModelRc::from(m_buttons.clone()));
    ui.set_cards(ModelRc::from(m_cards.clone()));
    ui.set_shelves(ModelRc::from(m_shelves.clone()));
    let follows = match &headless {
        Some(_) => Follows::in_memory(Vec::new()),
        None => Follows::load(std::path::Path::new(DATA)),
    };
    let app = App {
        sdk,
        ui: ui.as_weak(),
        twitch: Twitch::default(),
        follows,
        quality: match &headless {
            Some(_) => Quality::Auto,
            None => load_quality(std::path::Path::new(DATA)),
        },
        starting: false,
        positions: match &headless {
            Some(_) => Vec::new(),
            None => load_positions(std::path::Path::new(DATA)),
        },
        playing: None,
        positions_saved: std::time::Instant::now(),
        pictures: Pictures::new(headless.is_none()),
        stack: Vec::new(),
        query: String::new(),
        serial: 0,
        m_buttons,
        m_cards,
        m_shelves,
        m_rows: Vec::new(),
    };
    APP.with(|a| *a.borrow_mut() = Some(app));
    if let Some(run) = headless {
        ui.show().expect("show");
        with(|a| headless::stage(a, &run));
        headless::shoot(&ui, &run.shot);
        return;
    }
    platform::on_event(|e| with(|a| a.event(e)));
    if let Some(sdk) = sdk {
        // Where a video is, to start it there next time.
        match sdk.player_events() {
            Ok(events) => {
                std::thread::spawn(move || {
                    for e in events {
                        later(move |a| a.player_event(e));
                    }
                });
            }
            Err(e) => log::warn!("twitch: no player events: {e}"),
        }
    }
    ui.show().expect("show");
    if let Err(e) = slint::run_event_loop() {
        log::error!("{e}");
    }
}

/// Fetch what `place` shows (blocking: on a thread).
fn fetch(twitch: &Twitch, place: Place, follows: &[String], query: &str) -> Result<Content, matte_http::Error> {
    let lives = |s: Vec<Stream>| s.into_iter().map(Item::Live).collect::<Vec<_>>();
    Ok(match place {
        Place::Home => {
            let mut c = twitch.channels(follows)?;
            sort_followed(&mut c);
            Content::Home(c)
        }
        Place::Live => {
            let mut rows = vec![Row { title: "Le top en ce moment".into(), items: lives(twitch.top_streams(24)?) }];
            // Then the top categories' lives, a row each; one that fails
            // is left out.
            for g in twitch.top_games(6).unwrap_or_default() {
                match twitch.game_streams(&g.name, ROW) {
                    Ok(s) if !s.is_empty() => rows.push(Row { title: g.display.clone(), items: lives(s) }),
                    Ok(_) => {}
                    Err(e) => log::warn!("twitch: {}: {e}", g.name),
                }
            }
            Content::Rows(rows)
        }
        Place::Games => {
            const TITLES: [&str; 5] = ["Les plus regardées", "Populaires aussi", "À découvrir", "Encore plus", "Et toutes les autres"];
            let games = twitch.top_games(12 * TITLES.len())?;
            let rows = games.chunks(12).zip(TITLES).map(|(g, title)| Row { title: title.into(), items: g.iter().cloned().map(Item::Game).collect() }).collect();
            Content::Rows(rows)
        }
        Place::Game { name, .. } => {
            let mut s = twitch.game_streams(&name, 48)?;
            let rest = s.split_off(s.len().min(ROW));
            let mut rows = vec![Row { title: "Les plus regardés".into(), items: lives(s) }];
            if !rest.is_empty() {
                rows.push(Row { title: "À découvrir".into(), items: lives(rest) });
            }
            rows.retain(|r| !r.items.is_empty());
            Content::Rows(rows)
        }
        Place::Search => {
            let (live, off): (Vec<Channel>, Vec<Channel>) = twitch.search(query)?.into_iter().partition(|c| c.live.is_some());
            let mut rows = Vec::new();
            if !live.is_empty() {
                rows.push(Row { title: "En direct".into(), items: live.into_iter().map(Item::Channel).collect() });
            }
            if !off.is_empty() {
                rows.push(Row { title: "Chaînes".into(), items: off.into_iter().map(Item::Channel).collect() });
            }
            Content::Rows(rows)
        }
        Place::Channel { login } => match twitch.channel_page(&login)? {
            Some(p) => Content::Channel(p),
            None => Content::Failed(format!("Il n'y a pas de chaîne \"{login}\" sur Twitch.")),
        },
    })
}

/// What the hero shows.
#[derive(Debug, Clone, Default, PartialEq)]
struct Hero {
    kicker_live: bool,
    kicker: String,
    title: String,
    avatar: String,
    name: String,
    meta: String,
    text: String,
    backdrop: String,
    poster: String,
}

fn join(parts: &[String]) -> String {
    parts.iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(" - ")
}

impl Hero {
    fn live(s: &Stream) -> Hero {
        Hero {
            kicker_live: true,
            kicker: s.game.clone(),
            title: if s.title.is_empty() { s.name.clone() } else { s.title.clone() },
            avatar: s.avatar.clone(),
            name: s.name.clone(),
            meta: viewers(s.viewers),
            backdrop: twitch::large(&s.thumbnail),
            ..Default::default()
        }
    }

    fn channel(c: &Channel, latest: Option<&Video>) -> Hero {
        match &c.live {
            Some(s) => {
                Hero { avatar: c.avatar.clone(), meta: join(&[viewers(s.viewers), followers(c.followers)]), text: c.description.clone(), ..Hero::live(s) }
            }
            None => Hero {
                kicker: "Hors ligne".into(),
                title: c.name.clone(),
                meta: followers(c.followers),
                text: c.description.clone(),
                backdrop: latest.map(|v| twitch::large(&v.thumbnail)).unwrap_or_default(),
                ..Default::default()
            },
        }
    }

    fn video(v: &Video, channel: &Channel) -> Hero {
        Hero {
            kicker: join(&["Vidéo".into(), date(&v.published)]),
            title: v.title.clone(),
            avatar: channel.avatar.clone(),
            name: channel.name.clone(),
            meta: join(&[v.game.clone(), length(v.seconds), views(v.views)]),
            backdrop: twitch::large(&v.thumbnail),
            ..Default::default()
        }
    }

    fn game(g: &Game) -> Hero {
        Hero {
            kicker: "Catégorie".into(),
            title: g.display.clone(),
            meta: join(&[viewers(g.viewers), "en ce moment".into()]),
            text: "OK pour voir ses lives.".into(),
            poster: twitch::large(&g.box_art),
            ..Default::default()
        }
    }
}

impl App {
    fn event(&mut self, e: Event) {
        match e {
            Event::Open(uri) => self.open(uri),
            Event::Action(name) => self.action(&name),
            Event::Text(Some(text)) => self.search(text),
            // Back to Home after playing: who is live may have changed.
            Event::Visible(true) if self.stack.len() == 1 => self.load(),
            _ => {}
        }
    }

    /// The start screen, or a link it handles: `twitch:<login>`,
    /// `twitch://channel/<login>`, or a twitch.tv address.
    fn open(&mut self, uri: Option<String>) {
        if self.stack.is_empty() {
            self.go_home();
        }
        let Some(uri) = uri else { return };
        let rest = uri.trim_start_matches("twitch:").trim_start_matches("//").trim_start_matches("channel/");
        match twitch::as_login(rest) {
            Some(login) => self.push(Place::Channel { login }),
            None => log::warn!("twitch: a link it doesn't know: {uri}"),
        }
    }

    pub fn top(&self) -> &Page {
        self.stack.last().expect("a page")
    }

    fn top_mut(&mut self) -> &mut Page {
        self.stack.last_mut().expect("a page")
    }

    fn new_page(&mut self, place: Place) -> Page {
        self.serial += 1;
        let content = if place == Place::Search && self.query.is_empty() { Content::Nothing } else { Content::Loading };
        Page { place, content, serial: self.serial, zone: Zone::Rows, button: 0, row: 0, cols: Vec::new() }
    }

    fn go_home(&mut self) {
        let page = self.new_page(Place::Home);
        self.stack = vec![page];
        self.load();
        self.show();
    }

    fn push(&mut self, place: Place) {
        let page = self.new_page(place);
        self.stack.push(page);
        self.load();
        self.focus_first();
        self.show();
    }

    fn pop(&mut self) {
        if self.stack.len() > 1 {
            self.stack.pop();
            if self.stack.len() == 1 {
                // A channel may have been followed meanwhile.
                self.load();
            }
            self.show();
        }
    }

    fn on_home(&self) -> bool {
        self.top().place == Place::Home
    }

    /// Fetch what the top page shows, on a thread. What it showed stays
    /// until the answer comes, if it showed something.
    fn load(&mut self) {
        let (place, serial) = (self.top().place.clone(), self.top().serial);
        let twitch = self.twitch.clone();
        let follows = self.follows.logins().to_vec();
        let query = self.query.clone();
        if self.sdk.is_none() {
            return; // headless: the demo fills it
        }
        match place {
            Place::Search if query.is_empty() => return,
            Place::Home if follows.is_empty() => {
                self.top_mut().content = Content::Home(Vec::new());
                return;
            }
            _ => {}
        }
        if matches!(self.top().content, Content::Failed(_) | Content::Nothing) {
            self.top_mut().content = Content::Loading;
        }
        std::thread::spawn(move || {
            let content = fetch(&twitch, place, &follows, &query).unwrap_or_else(|e| {
                log::warn!("twitch: {e}");
                Content::Failed(format!("Twitch ne répond pas ({e}). Reviens en arrière et réessaie."))
            });
            later(move |a| a.loaded(serial, content));
        });
    }

    pub fn loaded(&mut self, serial: u64, content: Content) {
        let Some(page) = self.stack.iter_mut().find(|p| p.serial == serial) else { return };
        let first = matches!(page.content, Content::Loading);
        page.content = content;
        if self.top().serial == serial {
            if first && matches!(self.top().place, Place::Channel { .. }) {
                self.focus_first(); // on Watch
            }
            if first && self.top().place == Place::Search && !self.rows().is_empty() {
                let page = self.top_mut();
                (page.zone, page.row) = (Zone::Rows, 0); // on what was found
            }
            self.keep_focus_inside();
            self.show();
        }
    }

    fn buttons(&self) -> Vec<(PageButton, Target)> {
        let icons = self.ui.upgrade().map(|u| {
            let i = u.global::<Icons>();
            (i.get_play(), i.get_star(), i.get_check(), i.get_search(), i.get_tv(), i.get_grid(), i.get_monitor())
        });
        let (play, star, check, search, tv, grid, monitor) = icons.unwrap_or_default();
        let b = |label: &str, icon: &SharedString, primary| PageButton { label: label.into(), icon: icon.clone(), primary };
        let page = self.top();
        match (&page.place, &page.content) {
            (Place::Home, _) => vec![
                (b("Lives populaires", &tv, false), Target::Open(Place::Live)),
                (b("Catégories", &grid, false), Target::Open(Place::Games)),
                (b("Rechercher", &search, false), Target::Add),
            ],
            (Place::Channel { login }, Content::Channel(p)) => {
                let mut out = Vec::new();
                if let Some(s) = &p.channel.live {
                    out.push((b("Regarder le live", &play, true), Target::Watch(s.clone())));
                }
                let followed = self.follows.contains(login);
                out.push((if followed { b("Suivie", &check, false) } else { b("Suivre", &star, false) }, Target::Follow(login.clone())));
                out.push((b(&format!("Qualité : {}", self.quality.label()), &monitor, false), Target::Quality));
                out
            }
            _ => Vec::new(),
        }
    }

    /// The rows of the top page: their titles and what each card does.
    /// Home has one, its circles.
    fn rows(&self) -> Vec<(String, Vec<Target>)> {
        let page = self.top();
        let item = |i: &Item| Target::Item(i.clone());
        match &page.content {
            Content::Home(c) => vec![(String::new(), c.iter().cloned().map(|c| Target::Item(Item::Channel(c))).chain([Target::Add]).collect())],
            Content::Rows(rows) => rows.iter().filter(|r| !r.items.is_empty()).map(|r| (r.title.clone(), r.items.iter().map(item).collect())).collect(),
            Content::Channel(p) if !p.videos.is_empty() => {
                vec![("Vidéos récentes".into(), p.videos.iter().cloned().map(|v| Target::Item(Item::Video(v))).collect())]
            }
            _ => Vec::new(),
        }
    }

    fn focused(&self) -> Option<Target> {
        let page = self.top();
        if page.zone != Zone::Rows {
            return None;
        }
        self.rows().into_iter().nth(page.row).and_then(|(_, t)| t.into_iter().nth(page.col()))
    }

    fn focus_first(&mut self) {
        let (b, r, home) = (self.buttons().len(), self.rows().len(), self.on_home());
        let page = self.top_mut();
        page.zone = if home || b == 0 { Zone::Rows } else { Zone::Buttons };
        if page.zone == Zone::Rows && r == 0 && b > 0 {
            page.zone = Zone::Buttons;
        }
        if page.place == Place::Search && r == 0 {
            page.zone = Zone::Search;
        }
        page.button = 0;
        page.row = 0;
    }

    /// After new content: the focus where something is.
    fn keep_focus_inside(&mut self) {
        let b = self.buttons().len();
        let lens: Vec<usize> = self.rows().iter().map(|(_, t)| t.len()).collect();
        let page = self.top_mut();
        page.cols.resize(lens.len(), 0);
        for (c, n) in page.cols.iter_mut().zip(&lens) {
            *c = (*c).min(n.saturating_sub(1));
        }
        page.button = page.button.min(b.saturating_sub(1));
        page.row = page.row.min(lens.len().saturating_sub(1));
        let home = page.place == Place::Home;
        match page.zone {
            Zone::Buttons if b == 0 && !lens.is_empty() => page.zone = Zone::Rows,
            Zone::Rows if lens.is_empty() && b > 0 => page.zone = Zone::Buttons,
            Zone::Search if home => page.zone = Zone::Rows,
            _ => {}
        }
    }

    pub fn action(&mut self, name: &str) {
        self.keep_focus_inside();
        let b = self.buttons().len();
        let lens: Vec<usize> = self.rows().iter().map(|(_, t)| t.len()).collect();
        let (home, depth) = (self.on_home(), self.stack.len());
        let page = self.top_mut();
        let row_len = lens.get(page.row).copied().unwrap_or(0);
        match (page.zone, name) {
            (Zone::Search, "down") => {
                if b > 0 {
                    page.zone = Zone::Buttons;
                } else if !lens.is_empty() {
                    (page.zone, page.row) = (Zone::Rows, 0);
                }
            }
            (Zone::Search, "ok") => {
                self.keyboard();
                return;
            }
            (Zone::Buttons, "up") if !home => page.zone = Zone::Search,
            (Zone::Buttons, "left") => page.button = page.button.saturating_sub(1),
            (Zone::Buttons, "right") => page.button = (page.button + 1).min(b.saturating_sub(1)),
            (Zone::Buttons, "up") if home && !lens.is_empty() => page.zone = Zone::Rows,
            (Zone::Buttons, "down") if !home && !lens.is_empty() => {
                page.zone = Zone::Rows;
                page.row = 0;
            }
            (Zone::Buttons, "ok") => {
                let i = page.button;
                if let Some((_, t)) = self.buttons().into_iter().nth(i) {
                    self.press(t);
                }
                return;
            }
            (Zone::Rows, "left") if row_len > 0 => {
                let r = page.row;
                page.cols[r] = page.cols[r].saturating_sub(1);
            }
            (Zone::Rows, "right") if row_len > 0 => {
                let r = page.row;
                page.cols[r] = (page.cols[r] + 1).min(row_len - 1);
            }
            (Zone::Rows, "down") => {
                if home {
                    if b > 0 {
                        page.zone = Zone::Buttons;
                    }
                } else if page.row + 1 < lens.len() {
                    page.row += 1;
                }
            }
            (Zone::Rows, "up") => {
                if !home && page.row > 0 {
                    page.row -= 1;
                } else if !home && b > 0 {
                    page.zone = Zone::Buttons;
                } else if !home {
                    page.zone = Zone::Search;
                }
            }
            (Zone::Rows, "ok") => {
                if let Some(t) = self.focused() {
                    self.press(t);
                }
                return;
            }
            (Zone::Rows, "play" | "play-pause") => {
                match self.focused() {
                    Some(Target::Item(Item::Live(s) | Item::Channel(Channel { live: Some(s), .. }))) => self.watch(s),
                    Some(t @ Target::Item(Item::Video(_))) => self.press(t),
                    _ => {}
                }
                return;
            }
            (_, "back") => {
                if depth > 1 {
                    self.pop();
                } else if let Some(s) = self.sdk {
                    if let Err(e) = s.request_quit() {
                        log::warn!("twitch: quit: {e}");
                    }
                }
                return;
            }
            _ => return,
        }
        self.show();
    }

    fn press(&mut self, t: Target) {
        match t {
            Target::Item(Item::Live(s)) => self.push(Place::Channel { login: s.login }),
            Target::Item(Item::Channel(c)) => self.push(Place::Channel { login: c.login }),
            Target::Item(Item::Game(g)) => self.push(Place::Game { name: g.name, display: g.display }),
            Target::Item(Item::Video(v)) => {
                let channel = match &self.top().content {
                    Content::Channel(p) => p.channel.name.clone(),
                    _ => String::new(),
                };
                self.watch_video(v, channel)
            }
            Target::Open(place) => self.push(place),
            Target::Watch(s) => self.watch(s),
            Target::Follow(login) => {
                let now = self.follows.toggle(&login);
                self.toast(if now { "Chaîne suivie : elle est sur l'accueil" } else { "Tu ne suis plus cette chaîne" });
                self.show();
            }
            Target::Quality => {
                self.quality = self.quality.next();
                if self.sdk.is_some() {
                    save_quality(std::path::Path::new(DATA), self.quality);
                }
                self.show();
            }
            Target::Add => {
                self.push(Place::Search);
                self.keyboard();
            }
        }
    }

    fn keyboard(&self) {
        let Some(sdk) = self.sdk else { return };
        let r = sdk.request_text_with(&matte_sdk::RequestText {
            title: "Rechercher sur Twitch".into(),
            max_length: 64,
            secret: false,
            subtitle: Some("Le nom d'une chaîne".into()),
            initial: (!self.query.is_empty()).then(|| self.query.clone()),
            min_length: Some(1),
            done_label: Some("Rechercher".into()),
            layout: None,
        });
        if let Err(e) = r {
            log::warn!("twitch: keyboard: {e}");
        }
    }

    fn search(&mut self, text: String) {
        let text = text.trim().to_string();
        if text.is_empty() {
            return;
        }
        self.query = text;
        if self.top().place != Place::Search {
            self.push(Place::Search);
        }
        let page = self.top_mut();
        (page.content, page.zone, page.row) = (Content::Loading, Zone::Search, 0);
        page.cols.clear();
        self.load();
        self.show();
    }

    /// Play a live channel with the system player.
    fn watch(&mut self, s: Stream) {
        if self.sdk.is_none() || self.starting {
            return;
        }
        self.starting = true;
        self.playing = None;
        let (twitch, quality) = (self.twitch.clone(), self.quality);
        std::thread::spawn(move || {
            let url = twitch.live_url(&s.login, quality);
            later(move |a| match url {
                Ok(url) => a.play(matte_sdk::player::Play {
                    url,
                    title: s.name.clone(),
                    subtitle: Some(join(&[s.game.clone(), viewers(s.viewers)])),
                    about: Some(matte_sdk::player::About {
                        title: Some(s.title.clone()),
                        overview: Some(s.title.clone()),
                        genres: (!s.game.is_empty()).then(|| vec![s.game.clone()]),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                Err(e) => {
                    a.starting = false;
                    a.toast_error(format!("Impossible de lancer le live de {} : {e}", s.name))
                }
            });
        });
    }

    fn watch_video(&mut self, v: Video, channel: String) {
        if self.sdk.is_none() || self.starting {
            return;
        }
        self.starting = true;
        let (twitch, quality) = (self.twitch.clone(), self.quality);
        let start_ms = resume_at(&self.positions, &v.id, v.seconds);
        std::thread::spawn(move || {
            let url = twitch.video_url(&v.id, quality);
            later(move |a| match url {
                Ok(url) => {
                    if let Some(ms) = start_ms {
                        a.toast(&format!("Reprise à {}", clock(ms)));
                    }
                    a.playing = Some((v.id.clone(), url.clone()));
                    a.play(matte_sdk::player::Play {
                        url,
                        start_ms,
                        title: v.title.clone(),
                        subtitle: Some(join(&[channel, date(&v.published)])),
                        about: Some(matte_sdk::player::About {
                            runtime_min: (v.seconds > 0).then_some((v.seconds / 60) as i64),
                            genres: (!v.game.is_empty()).then(|| vec![v.game.clone()]),
                            ..Default::default()
                        }),
                        ..Default::default()
                    })
                }
                Err(e) => {
                    a.starting = false;
                    a.toast_error(format!("Impossible de lancer la vidéo : {e}"))
                }
            });
        });
    }

    fn play(&mut self, request: matte_sdk::player::Play) {
        self.starting = false;
        let Some(sdk) = self.sdk else { return };
        if let Err(e) = sdk.play(&request) {
            log::warn!("twitch: play: {e}");
            self.toast_error("Le lecteur n'a pas pu s'ouvrir.".into());
        }
    }

    /// The player's news: where the video playing is, kept to start it
    /// there next time.
    pub fn player_event(&mut self, e: matte_sdk::player::Event) {
        use matte_sdk::player::EventKind;
        let Some((id, url)) = &self.playing else { return };
        if *url != e.url {
            return;
        }
        let id = id.clone();
        let ended = e.kind == EventKind::Ended;
        if ended && e.finished == Some(true) {
            self.positions.retain(|(i, _)| *i != id);
        } else {
            remember(&mut self.positions, &id, e.position_ms);
        }
        if ended {
            self.playing = None;
        }
        if ended || self.positions_saved.elapsed() > std::time::Duration::from_secs(15) {
            self.positions_saved = std::time::Instant::now();
            save_positions(std::path::Path::new(DATA), &self.positions);
        }
    }

    fn toast(&self, text: &str) {
        if let Some(s) = self.sdk {
            let _ = s.notify(text, matte_sdk::Tone::Success, false);
        }
    }

    fn toast_error(&self, text: String) {
        log::warn!("twitch: {text}");
        if let Some(s) = self.sdk {
            let text: String = text.chars().take(200).collect();
            let _ = s.notify(&text, matte_sdk::Tone::Warning, true);
        }
    }

    /// A picture came: the cards and the hero that show it.
    pub fn picture_arrived(&mut self) {
        self.show_cards();
        self.show_hero();
    }

    fn page_title(&self) -> String {
        let page = self.top();
        let at = match (&page.place, &page.content) {
            (Place::Home, _) => String::new(),
            (Place::Live, _) => "Lives populaires".into(),
            (Place::Games, _) => "Catégories".into(),
            (Place::Search, _) => "Rechercher".into(),
            (Place::Game { display, .. }, _) => format!("Catégories - {display}"),
            (Place::Channel { .. }, Content::Channel(p)) => format!("Chaînes - {}", p.channel.name),
            (Place::Channel { login }, _) => format!("Chaînes - {login}"),
        };
        format!("Twitch - {at}")
    }

    /// What the hero shows: the focused card, or the page itself.
    fn hero(&self) -> Hero {
        let page = self.top();
        let channel = match &page.content {
            Content::Channel(p) => Some(p),
            _ => None,
        };
        match self.focused() {
            Some(Target::Item(Item::Live(s))) => return Hero::live(&s),
            Some(Target::Item(Item::Channel(c))) => {
                let mut h = Hero::channel(&c, None);
                if c.live.is_none() {
                    (h.avatar, h.name) = (c.avatar.clone(), format!("@{}", c.login));
                }
                return h;
            }
            Some(Target::Item(Item::Game(g))) => return Hero::game(&g),
            Some(Target::Item(Item::Video(v))) => return Hero::video(&v, &channel.map(|p| p.channel.clone()).unwrap_or_default()),
            _ => {}
        }
        if let Some(p) = channel {
            return Hero::channel(&p.channel, p.videos.first());
        }
        let (title, kicker) = match &page.place {
            Place::Live => ("Lives populaires", "Les chaînes les plus regardées en ce moment"),
            Place::Games => ("Catégories", "Les jeux et catégories les plus regardés"),
            Place::Search => ("", ""),
            Place::Game { display, .. } => (display.as_str(), "Les chaînes en direct dans cette catégorie"),
            Place::Channel { login } => (login.as_str(), ""),
            Place::Home => ("", ""),
        };
        Hero { title: title.into(), kicker: kicker.into(), ..Default::default() }
    }

    fn show_hero(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if self.on_home() {
            return;
        }
        let h = self.hero();
        ui.set_hero_kicker_live(h.kicker_live);
        ui.set_hero_kicker(h.kicker.into());
        ui.set_hero_title(h.title.into());
        ui.set_hero_name(h.name.into());
        ui.set_hero_meta(h.meta.into());
        ui.set_hero_text(h.text.into());
        let avatar = self.pictures.get(&h.avatar, HERO_AVATAR);
        ui.set_hero_has_avatar(avatar.is_some());
        ui.set_hero_avatar(avatar.unwrap_or_default());
        let backdrop = self.pictures.get(&h.backdrop, BACKDROP);
        ui.set_hero_has_backdrop(backdrop.is_some());
        ui.set_hero_backdrop(backdrop.unwrap_or_default());
        let poster = self.pictures.get(&h.poster, POSTER);
        ui.set_hero_has_poster(poster.is_some());
        ui.set_hero_poster(poster.unwrap_or_default());
    }

    /// Put the top page on screen.
    pub fn show(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        self.pictures.set_scale(ui.window().scale_factor());
        self.keep_focus_inside();
        let page = self.top().clone();
        let home = page.place == Place::Home;
        ui.set_home(home);
        ui.set_search_page(page.place == Place::Search);
        ui.set_query(self.query.as_str().into());
        ui.set_zone(match page.zone {
            Zone::Search => 0,
            Zone::Buttons => 1,
            Zone::Rows => 2,
        });
        ui.set_button_index(page.button as i32);
        ui.set_grid_index(page.col() as i32);
        ui.set_row_index(page.row as i32);
        ui.set_page_key(SharedString::from(format!("{}", page.serial)));
        ui.set_page_title(self.page_title().into());
        if home {
            ui.set_heading("Twitch".into());
            ui.set_info(
                match &page.content {
                    Content::Home(c) if c.is_empty() => "Ajoute tes chaînes préférées pour les retrouver ici".into(),
                    Content::Home(c) => match c.iter().filter(|c| c.live.is_some()).count() {
                        0 => "Aucune de tes chaînes n'est en direct".into(),
                        1 => "1 de tes chaînes est en direct".into(),
                        n => format!("{n} de tes chaînes sont en direct"),
                    },
                    _ => String::new(),
                }
                .into(),
            );
        }
        let (busy, message, error) = match &page.content {
            Content::Loading => (true, String::new(), false),
            Content::Failed(why) => (false, why.clone(), true),
            Content::Nothing => (false, "Écris le nom d'une chaîne, ou son adresse twitch.tv : les chaînes en direct viennent en premier.".into(), false),
            Content::Rows(r) if r.iter().all(|r| r.items.is_empty()) => match page.place {
                Place::Search => (false, format!("Aucune chaîne trouvée pour \"{}\".", self.query), false),
                _ => (false, "Personne n'est en direct ici en ce moment.".into(), false),
            },
            Content::Channel(p) if p.videos.is_empty() => (false, "Cette chaîne n'a pas de vidéos à revoir.".into(), false),
            _ => (false, String::new(), false),
        };
        ui.set_busy(busy);
        ui.set_message(message.into());
        ui.set_error(error);
        let buttons: Vec<PageButton> = self.buttons().into_iter().map(|(b, _)| b).collect();
        update_model(&self.m_buttons, buttons);
        self.show_cards();
        self.show_hero();
    }

    fn show_cards(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let home = self.on_home();
        let rows = self.rows();
        let page = self.top().clone();
        if home {
            let cards: Vec<Card> = rows.first().map(|(_, t)| t.iter().map(|t| self.card(t, true)).collect()).unwrap_or_default();
            update_model(&self.m_cards, cards);
            update_model(&self.m_shelves, Vec::new());
            self.m_rows.clear();
        } else {
            update_model(&self.m_cards, Vec::new());
            // The rows' cards, each row's model kept, so a row keeps its
            // animations when a picture comes.
            let mut y = 0.0;
            let mut shelves = Vec::new();
            for (i, (title, targets)) in rows.iter().enumerate() {
                let tall = targets.iter().any(|t| matches!(t, Target::Item(Item::Game(_))));
                let cards: Vec<Card> = targets.iter().map(|t| self.card(t, false)).collect();
                if i >= self.m_rows.len() {
                    self.m_rows.push(Rc::new(VecModel::default()));
                }
                update_model(&self.m_rows[i], cards);
                shelves.push(Shelf {
                    title: title.as_str().into(),
                    cards: ModelRc::from(self.m_rows[i].clone()),
                    tall,
                    col: page.cols.get(i).copied().unwrap_or(0) as i32,
                    y,
                });
                y += if tall { TALL_ROW } else { WIDE_ROW };
            }
            self.m_rows.truncate(rows.len());
            update_model(&self.m_shelves, shelves);
        }
        let live = matches!(self.focused(), Some(Target::Item(Item::Live(_) | Item::Channel(Channel { live: Some(_), .. }))));
        ui.set_play_hint(live);
    }

    fn card(&mut self, t: &Target, home: bool) -> Card {
        let mut card = Card::default();
        let (url, size) = match t {
            Target::Item(Item::Channel(c)) if home => {
                card.title = c.name.as_str().into();
                card.line1 = c.live.as_ref().map(|s| s.game.clone()).filter(|g| !g.is_empty()).unwrap_or_else(|| "Hors ligne".into()).into();
                card.live = c.live.is_some();
                (c.avatar.clone(), CIRCLE)
            }
            Target::Add => {
                card.title = "Ajouter une chaîne".into();
                card.add = true;
                (String::new(), CIRCLE)
            }
            Target::Item(Item::Live(s)) => {
                (card.title, card.line1, card.badge, card.live) = (s.name.as_str().into(), s.game.as_str().into(), viewers(s.viewers).into(), true);
                (s.thumbnail.clone(), WIDE_PICTURE)
            }
            Target::Item(Item::Game(g)) => {
                (card.title, card.line1) = (g.display.as_str().into(), viewers(g.viewers).into());
                (g.box_art.clone(), TALL_PICTURE)
            }
            Target::Item(Item::Channel(c)) => match &c.live {
                Some(s) => {
                    (card.title, card.line1, card.badge, card.live) = (c.name.as_str().into(), s.game.as_str().into(), viewers(s.viewers).into(), true);
                    (s.thumbnail.clone(), WIDE_PICTURE)
                }
                None => {
                    (card.title, card.line1, card.round) = (c.name.as_str().into(), followers(c.followers).into(), true);
                    (c.avatar.clone(), CARD_AVATAR)
                }
            },
            Target::Item(Item::Video(v)) => {
                (card.title, card.line1, card.badge) = (v.title.as_str().into(), date(&v.published).into(), length(v.seconds).into());
                (v.thumbnail.clone(), WIDE_PICTURE)
            }
            _ => (String::new(), WIDE_PICTURE),
        };
        card.mono = mono(&card.title).into();
        if let Some(p) = self.pictures.get(&url, size) {
            card.picture = p;
            card.has_picture = true;
        }
        card
    }
}

fn load_quality(dir: &std::path::Path) -> Quality {
    std::fs::read_to_string(dir.join(QUALITY_FILE)).ok().and_then(|s| Quality::from_label(&s)).unwrap_or_default()
}

fn load_positions(dir: &std::path::Path) -> Vec<(String, i64)> {
    let text = std::fs::read_to_string(dir.join(POSITIONS_FILE)).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let (id, ms) = l.split_once(' ')?;
            Some((id.to_string(), ms.trim().parse().ok()?))
        })
        .collect()
}

fn save_positions(dir: &std::path::Path, positions: &[(String, i64)]) {
    let text: String = positions.iter().map(|(id, ms)| format!("{id} {ms}\n")).collect();
    if let Err(e) = std::fs::write(dir.join(POSITIONS_FILE), text) {
        log::warn!("twitch: keeping where videos were left: {e}");
    }
}

/// `id` was left at `ms`: last in the list, the oldest forgotten.
fn remember(positions: &mut Vec<(String, i64)>, id: &str, ms: i64) {
    positions.retain(|(i, _)| i != id);
    positions.push((id.to_string(), ms));
    if positions.len() > POSITIONS_KEPT {
        positions.drain(..positions.len() - POSITIONS_KEPT);
    }
}

/// Where to start video `id` of `seconds`: where it was left, unless that
/// is near its start or its end.
fn resume_at(positions: &[(String, i64)], id: &str, seconds: u64) -> Option<i64> {
    let (_, ms) = positions.iter().find(|(i, _)| i == id)?;
    let end = seconds as i64 * 1000;
    (*ms > RESUME_MARGIN_MS && (end == 0 || *ms < end - RESUME_MARGIN_MS)).then_some(*ms)
}

/// 1:02:03, or 2:03 under an hour.
fn clock(ms: i64) -> String {
    let s = ms / 1000;
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, m, s) => format!("{m}:{s:02}"),
        (h, m, s) => format!("{h}:{m:02}:{s:02}"),
    }
}

fn save_quality(dir: &std::path::Path, q: Quality) {
    if let Err(e) = std::fs::write(dir.join(QUALITY_FILE), q.label()) {
        log::warn!("twitch: keeping the quality: {e}");
    }
}

/// Live channels first, the most watched first; then the others by name.
fn sort_followed(c: &mut [Channel]) {
    c.sort_by(|a, b| match (&a.live, &b.live) {
        (Some(x), Some(y)) => y.viewers.cmp(&x.viewers),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
    });
}

/// Refresh `model` with `rows`, touching only those that changed.
fn update_model<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    for (i, r) in rows.iter().enumerate() {
        if i < model.row_count() {
            if model.row_data(i).as_ref() != Some(r) {
                model.set_row_data(i, r.clone());
            }
        } else {
            model.push(r.clone());
        }
    }
    while model.row_count() > rows.len() {
        model.remove(model.row_count() - 1);
    }
}

/// A number the French way: 1 234, 12,3 k, 1,2 M.
pub fn short_number(n: u64) -> String {
    fn one_decimal(x: f64) -> String {
        let s = format!("{x:.1}");
        s.trim_end_matches(".0").replace('.', ",")
    }
    match n {
        0..=9_999 => {
            let s = n.to_string();
            if s.len() > 3 {
                format!("{}\u{202f}{}", &s[..s.len() - 3], &s[s.len() - 3..])
            } else {
                s
            }
        }
        10_000..=999_999 => format!("{}\u{202f}k", one_decimal(n as f64 / 1000.0)),
        _ => format!("{}\u{202f}M", one_decimal(n as f64 / 1_000_000.0)),
    }
}

pub fn viewers(n: u64) -> String {
    match n {
        0 => String::new(),
        1 => "1 spectateur".into(),
        n => format!("{} spectateurs", short_number(n)),
    }
}

fn views(n: u64) -> String {
    match n {
        0 => String::new(),
        1 => "1 vue".into(),
        n => format!("{} vues", short_number(n)),
    }
}

fn followers(n: u64) -> String {
    match n {
        0 => String::new(),
        1 => "1 follower".into(),
        n => format!("{} followers", short_number(n)),
    }
}

/// A video's length: "2 h 05", "42 min".
pub fn length(seconds: u64) -> String {
    let (h, m) = (seconds / 3600, seconds % 3600 / 60);
    match (h, m) {
        (0, 0) => String::new(),
        (0, m) => format!("{m} min"),
        (h, m) => format!("{h} h {m:02}"),
    }
}

/// "2026-12-18T20:01:00Z" -> "18/12/2026".
pub fn date(iso: &str) -> String {
    let d = iso.get(..10).unwrap_or_default();
    let p: Vec<&str> = d.split('-').collect();
    match p.as_slice() {
        [y, m, d] if y.len() == 4 => format!("{d}/{m}/{y}"),
        _ => String::new(),
    }
}

/// Two letters for a card without its picture.
fn mono(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).take(2).collect::<String>().to_uppercase()
}

/// The log, on stderr: Matte keeps an app's stderr (`matte-appctl logs`).
mod logger {
    struct Stderr;

    impl log::Log for Stderr {
        fn enabled(&self, m: &log::Metadata) -> bool {
            m.level() <= log::Level::Info
        }

        fn log(&self, r: &log::Record) {
            if self.enabled(r.metadata()) {
                eprintln!("{} {}", r.level(), r.args());
            }
        }

        fn flush(&self) {}
    }

    pub fn init() {
        if log::set_logger(&Stderr).is_ok() {
            log::set_max_level(log::LevelFilter::Info);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_the_french_way() {
        assert_eq!(short_number(950), "950");
        assert_eq!(short_number(1234), "1\u{202f}234");
        assert_eq!(short_number(12_340), "12,3\u{202f}k");
        assert_eq!(short_number(40_000), "40\u{202f}k");
        assert_eq!(short_number(1_260_000), "1,3\u{202f}M");
        assert_eq!(viewers(1), "1 spectateur");
    }

    #[test]
    fn lengths_and_dates() {
        assert_eq!(length(42 * 60), "42 min");
        assert_eq!(length(2 * 3600 + 5 * 60), "2 h 05");
        assert_eq!(date("2026-12-18T20:01:00Z"), "18/12/2026");
        assert_eq!(date(""), "");
    }

    #[test]
    fn the_quality_is_kept() {
        let dir = std::env::temp_dir().join(format!("matte-twitch-quality-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(load_quality(&dir), Quality::Auto);
        save_quality(&dir, Quality::P720);
        assert_eq!(load_quality(&dir), Quality::P720);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_video_starts_where_it_was_left() {
        let dir = std::env::temp_dir().join(format!("matte-twitch-positions-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut p = load_positions(&dir);
        assert!(p.is_empty());
        remember(&mut p, "1", 5_000);
        remember(&mut p, "2", 600_000);
        remember(&mut p, "1", 3_723_000);
        save_positions(&dir, &p);
        let p = load_positions(&dir);
        assert_eq!(p, [("2".to_string(), 600_000), ("1".to_string(), 3_723_000)]);
        assert_eq!(resume_at(&p, "1", 7200), Some(3_723_000));
        assert_eq!(resume_at(&p, "1", 3740), None, "near its end: from the start");
        assert_eq!(resume_at(&p, "3", 7200), None);
        assert_eq!(clock(3_723_000), "1:02:03");
        assert_eq!(clock(123_000), "2:03");
        let mut many = Vec::new();
        for i in 0..POSITIONS_KEPT + 5 {
            remember(&mut many, &i.to_string(), 60_000);
        }
        assert_eq!(many.len(), POSITIONS_KEPT);
        assert_eq!(many[0].0, "5", "the oldest forgotten");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn followed_channels_live_first() {
        let live = |n: &str, v| Channel { login: n.into(), name: n.into(), live: Some(Stream { viewers: v, ..Default::default() }), ..Default::default() };
        let off = |n: &str| Channel { login: n.into(), name: n.into(), ..Default::default() };
        let mut c = vec![off("b"), live("x", 10), off("a"), live("y", 99)];
        sort_followed(&mut c);
        let names: Vec<&str> = c.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["y", "x", "a", "b"]);
    }
}
