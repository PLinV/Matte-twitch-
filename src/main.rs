//! Twitch for Matte: the channels the viewer follows, the most watched
//! lives, the categories, the channels' past broadcasts and their clips,
//! played with the system's player.
//!
//! One window (ui/main.slint). Home shows the followed channels as big
//! circles and pills (Resume, Popular lives, Categories, Search), in the
//! spirit of the Jellyfin app's "Who's watching?". Every other page
//! browses: rows of cards, and what has the focus big at the top (the
//! hero). Pages are pushed on a stack over Home; Back goes down it. The
//! focus lives here and goes to the UI as properties. Everything that
//! reaches Twitch runs on a thread of its own; its answer comes back to
//! the UI thread with `slint::invoke_from_event_loop`.

mod files;
mod follows;
mod fonts;
mod headless;
mod lang;
mod pictures;
mod platform;
mod previews;
mod twitch;

use follows::Follows;
use lang::tr;
use matte_sdk::{Event, Intent};
use pictures::Pictures;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use twitch::{Channel, ChannelPage, Clip, Found, Game, Language, Popular, Quality, Stream, Twitch, Video};

slint::include_modules!();

/// The app's folder in its container: kept until it is removed.
const DATA: &str = "/data";
/// What the system may empty: pictures handed to the shell.
const CACHE: &str = "/cache";
/// Where the choices are kept, in `DATA`.
const QUALITY_FILE: &str = "quality";
const LANGUAGE_FILE: &str = "language";
/// Where each video was left, in `DATA`: "id milliseconds" lines.
const POSITIONS_FILE: &str = "positions";
/// So many videos are remembered, the last watched.
const POSITIONS_KEPT: usize = 200;
/// A video left this close to its start or its end starts from its start.
const RESUME_MARGIN_MS: i64 = 30_000;
/// So many of the last videos begun are on the Resume page.
const RESUMED: usize = 24;
/// The row of Matte's Home that shows them, and how many it has.
const HOME_ROW: &str = "resume";
const HOME_RESUMED: usize = 10;
const HOME_PICTURE: &str = "home-";
const HOME_PICTURE_LIMIT: u64 = 4 << 20;
/// How long a video waits for its chapters and previews once its address
/// is known.
const EXTRAS_PATIENCE: Duration = Duration::from_millis(1500);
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
/// How many cards of a row are at least partly on screen.
const WIDE_SHOWN: usize = 5;
const TALL_SHOWN: usize = 8;
/// How many lives each row of a page asks for.
const ROW: usize = 16;
/// What a page shows is asked again past this age while it is on screen,
/// unless a key was pressed in the last `IDLE`: cards may move.
const REFRESH: Duration = Duration::from_secs(120);
const IDLE: Duration = Duration::from_secs(5);
/// The same when the app comes back on screen, after playing.
const REFRESH_BACK: Duration = Duration::from_secs(20);
/// How often to look at the page's age.
const TICK: Duration = Duration::from_secs(30);
/// A page still empty after this says that Twitch doesn't answer: without
/// a network, looking up its name alone takes longer to give up.
const PATIENCE: Duration = Duration::from_secs(10);
/// Pictures that come within this are shown together.
const PICTURES_TOGETHER: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    /// The followed channels, and the way to everything else.
    Home,
    /// The most watched lives, and those of the top categories.
    Live,
    Games,
    Search,
    /// The videos begun and not finished.
    Resume,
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
    Clip(Clip),
}

/// A row of a page, as it came from Twitch.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub title: String,
    pub items: Vec<Item>,
}

/// What the buttons can be turned into a list of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    Quality,
    Language,
}

/// What a page has to show.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Loading,
    Failed(String),
    /// A channel Twitch doesn't know.
    Missing,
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
    /// Tells this page from the others.
    serial: u64,
    /// The last question it asked Twitch: the answer to an older one is
    /// dropped.
    pub asked: u64,
    asked_at: Instant,
    /// What the search page looks for.
    query: String,
    /// The buttons are what there is to choose from.
    choosing: Option<Choice>,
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

    /// Its rows: their titles and what each card does. Home has one, its
    /// circles.
    fn rows(&self) -> Vec<(String, Vec<Target>)> {
        let item = |i: &Item| Target::Item(i.clone());
        match &self.content {
            Content::Home(c) => vec![(String::new(), c.iter().cloned().map(|c| Target::Item(Item::Channel(c))).chain([Target::Add]).collect())],
            Content::Rows(rows) => rows.iter().filter(|r| !r.items.is_empty()).map(|r| (r.title.clone(), r.items.iter().map(item).collect())).collect(),
            Content::Channel(p) => {
                let videos = p.videos.iter().cloned().map(|v| Target::Item(Item::Video(v))).collect();
                let clips = p.clips.iter().cloned().map(|c| Target::Item(Item::Clip(c))).collect();
                let rows: [(String, Vec<Target>); 2] =
                    [(tr("Recent videos", "Vidéos récentes").into(), videos), (tr("This month's clips", "Clips du mois").into(), clips)];
                rows.into_iter().filter(|(_, t)| !t.is_empty()).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Show `content` instead, the focus on the card it was on if its row
    /// still has it, wherever both are now.
    fn update(&mut self, content: Content) {
        let was = self.rows().into_iter().nth(self.row).and_then(|(title, t)| Some((title, t.get(self.col())?.id()?.to_string())));
        self.content = content;
        let Some((title, id)) = was else { return };
        let rows = self.rows();
        let Some(row) = rows.iter().position(|(t, _)| *t == title) else { return };
        if let Some(col) = rows[row].1.iter().position(|t| t.id() == Some(&id)) {
            self.cols.resize(rows.len(), 0);
            (self.row, self.cols[row]) = (row, col);
        }
    }
}

/// What a card or a button does.
#[derive(Debug, Clone, PartialEq)]
enum Target {
    Item(Item),
    Watch(Stream),
    Follow(String),
    /// What there is to choose from, in place of the buttons.
    Choices(Choice),
    /// This quality, for every live and video.
    Quality(Quality),
    /// Lives in this language.
    Language(Language),
    Open(Place),
    /// Home's "Add a channel" and "Search": Search, with the keyboard up.
    Add,
    /// Ask Twitch again.
    Retry,
}

impl Target {
    /// What tells a card from the others of its row.
    fn id(&self) -> Option<&str> {
        match self {
            Target::Item(Item::Live(s)) => Some(&s.login),
            Target::Item(Item::Channel(c)) => Some(&c.login),
            Target::Item(Item::Game(g)) => Some(&g.name),
            Target::Item(Item::Video(v)) => Some(&v.id),
            Target::Item(Item::Clip(c)) => Some(&c.slug),
            Target::Add => Some("+"),
            _ => None,
        }
    }

    /// The address and size of a card's picture; `home`: in a circle.
    fn picture(&self, home: bool) -> (&str, (u32, u32)) {
        match self {
            Target::Item(Item::Channel(c)) if home => (&c.avatar, CIRCLE),
            Target::Item(Item::Live(s) | Item::Channel(Channel { live: Some(s), .. })) => (&s.thumbnail, WIDE_PICTURE),
            Target::Item(Item::Channel(c)) => (&c.avatar, CARD_AVATAR),
            Target::Item(Item::Game(g)) => (&g.box_art, TALL_PICTURE),
            Target::Item(Item::Video(v)) => (&v.thumbnail, WIDE_PICTURE),
            Target::Item(Item::Clip(c)) => (&c.thumbnail, WIDE_PICTURE),
            _ => ("", WIDE_PICTURE),
        }
    }
}

pub struct App {
    sdk: Option<&'static matte_sdk::App>,
    /// Where it keeps its files; nowhere in headless runs.
    dir: Option<PathBuf>,
    ui: slint::Weak<TwitchWindow>,
    twitch: Twitch,
    follows: Follows,
    quality: Quality,
    language: Language,
    /// A live or a video is being asked for: which request, and what to
    /// say meanwhile.
    starting: Option<(u64, String)>,
    /// Where videos were left (id, ms), the last watched last.
    positions: Vec<(String, i64)>,
    /// The video playing: its id and the address the player was given.
    playing: Option<(String, String)>,
    /// When `positions` was last written.
    positions_saved: Instant,
    pictures: Pictures,
    /// Pictures came and will be shown in a moment.
    pictures_due: bool,
    stack: Vec<Page>,
    /// The last thing searched, to start from.
    query: String,
    /// Numbers pages and requests.
    serial: u64,
    /// On screen: not under the player or the keyboard.
    visible: bool,
    /// When a key was last pressed.
    pressed_at: Instant,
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
    lang::set(&box_language(sdk));
    fonts::load();
    let ui = TwitchWindow::new().expect("window");
    ui.set_reduce_motion(false);
    let app = App::new(&ui, sdk, sdk.map(|_| PathBuf::from(DATA)));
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
    let tick = slint::Timer::default();
    tick.start(slint::TimerMode::Repeated, TICK, || with(App::tick));
    ui.show().expect("show");
    if let Err(e) = slint::run_event_loop() {
        log::error!("{e}");
    }
}

/// The system's answer, else what it (or who runs the app headless)
/// started the app with. Once asked, `Event::Language` says when it changes.
fn box_language(sdk: Option<&matte_sdk::App>) -> String {
    let asked = sdk.and_then(|s| s.language().map_err(|e| log::warn!("twitch: the box's language: {e}")).ok());
    asked.or_else(|| std::env::var("MATTE_LANGUAGE").ok()).unwrap_or_default()
}

/// What a page asks for, besides its place.
struct Ask {
    follows: Vec<String>,
    query: String,
    language: Language,
    positions: Vec<(String, i64)>,
}

/// Fetch what `place` shows (blocking: on a thread).
fn fetch(twitch: &Twitch, place: Place, ask: &Ask) -> Result<Content, twitch::Error> {
    let lives = |s: Vec<Stream>| s.into_iter().map(Item::Live).collect::<Vec<_>>();
    Ok(match place {
        Place::Home => {
            let mut c = twitch.channels(&ask.follows)?;
            add_missing(&mut c, &ask.follows);
            sort_followed(&mut c);
            Content::Home(c)
        }
        Place::Live => {
            let Popular { top, categories } = twitch.popular(ask.language, 24, 6, ROW)?;
            let mut rows = vec![Row { title: tr("Top streams right now", "Le top en ce moment").into(), items: lives(top) }];
            rows.extend(categories.into_iter().map(|(title, s)| Row { title, items: lives(s) }));
            Content::Rows(rows)
        }
        Place::Games => {
            let titles = tr(
                ["Most watched", "Also popular", "Worth a look", "Even more", "And all the others"],
                ["Les plus regardées", "Populaires aussi", "À découvrir", "Encore plus", "Et toutes les autres"],
            );
            let games = twitch.top_games(12 * titles.len())?;
            let rows = games.chunks(12).zip(titles).map(|(g, title)| Row { title: title.into(), items: g.iter().cloned().map(Item::Game).collect() }).collect();
            Content::Rows(rows)
        }
        Place::Game { name, .. } => {
            let mut s = twitch.game_streams(&name, ask.language, 48)?;
            let rest = s.split_off(s.len().min(ROW));
            let mut rows = vec![Row { title: tr("Most watched", "Les plus regardés").into(), items: lives(s) }];
            if !rest.is_empty() {
                rows.push(Row { title: tr("Worth a look", "À découvrir").into(), items: lives(rest) });
            }
            rows.retain(|r| !r.items.is_empty());
            Content::Rows(rows)
        }
        Place::Search => Content::Rows(found_rows(twitch.search(&ask.query)?, &ask.query)),
        Place::Resume => {
            let ids = last_begun(&ask.positions, RESUMED);
            let begun = twitch.videos(&ids)?.into_iter().filter(|v| resume_at(&ask.positions, &v.id, v.seconds).is_some());
            Content::Rows(vec![Row { title: tr("Continue watching", "Reprendre la lecture").into(), items: begun.map(Item::Video).collect() }])
        }
        Place::Channel { login } => match twitch.channel_page(&login)? {
            Some(p) => Content::Channel(p),
            None => Content::Missing,
        },
    })
}

/// The rows of a search: the channels, the live ones first, then the
/// categories, unless it is a category's own name.
fn found_rows(found: Found, query: &str) -> Vec<Row> {
    let (live, off): (Vec<Channel>, Vec<Channel>) = found.channels.into_iter().partition(|c| c.live.is_some());
    let exact = found.games.iter().any(|g| g.display.to_lowercase() == query.trim().to_lowercase());
    let mut rows = vec![
        Row { title: tr("Live now", "En direct").into(), items: live.into_iter().map(Item::Channel).collect() },
        Row { title: tr("Channels", "Chaînes").into(), items: off.into_iter().map(Item::Channel).collect() },
        Row { title: tr("Categories", "Catégories").into(), items: found.games.into_iter().map(Item::Game).collect() },
    ];
    if exact {
        rows.rotate_right(1);
    }
    rows.retain(|r| !r.items.is_empty());
    rows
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
            meta: join(&[viewers(s.viewers), since(&s.started, now())]),
            backdrop: twitch::large(&s.thumbnail),
            ..Default::default()
        }
    }

    fn channel(c: &Channel, page: Option<&ChannelPage>) -> Hero {
        let latest = page.and_then(|p| p.videos.first());
        let next = page.and_then(|p| p.next.as_ref()).and_then(|n| Some((within(&n.at, now())?, n.title.clone())));
        match &c.live {
            Some(s) => {
                let live = Hero::live(s);
                Hero { avatar: c.avatar.clone(), meta: join(&[live.meta.clone(), followers(c.followers)]), text: c.description.clone(), ..live }
            }
            None => Hero {
                kicker: join(&[
                    tr("Offline", "Hors ligne").into(),
                    next.as_ref().map(|(when, _)| tr(format!("next stream {when}"), format!("prochain live {when}"))).unwrap_or_default(),
                ]),
                title: c.name.clone(),
                meta: join(&[
                    followers(c.followers),
                    next.filter(|(_, title)| !title.is_empty())
                        .map(|(_, title)| tr(format!("Coming up: {title}"), format!("Au programme : {title}")))
                        .unwrap_or_default(),
                ]),
                text: c.description.clone(),
                backdrop: latest.map(|v| twitch::large(&v.thumbnail)).unwrap_or_default(),
                ..Default::default()
            },
        }
    }

    fn video(v: &Video, left_at: Option<i64>) -> Hero {
        Hero {
            kicker: join(&[tr("Video", "Vidéo").into(), date(&v.published)]),
            title: v.title.clone(),
            avatar: v.avatar.clone(),
            name: v.channel.clone(),
            meta: join(&[v.game.clone(), length(v.seconds), views(v.views)]),
            text: left_at.map(clock).map(|at| tr(format!("Resumes at {at}"), format!("Reprend à {at}"))).unwrap_or_default(),
            backdrop: twitch::large(&v.thumbnail),
            ..Default::default()
        }
    }

    fn clip(c: &Clip) -> Hero {
        Hero {
            kicker: join(&["Clip".into(), date(&c.created)]),
            title: c.title.clone(),
            avatar: c.avatar.clone(),
            name: c.channel.clone(),
            meta: join(&[c.game.clone(), format!("{} s", c.seconds), views(c.views)]),
            backdrop: c.thumbnail.clone(),
            ..Default::default()
        }
    }

    fn game(g: &Game) -> Hero {
        Hero {
            kicker: tr("Category", "Catégorie").into(),
            title: g.display.clone(),
            meta: match viewers(g.viewers) {
                v if v.is_empty() => v,
                v => tr(format!("{v} right now"), format!("{v} en ce moment")),
            },
            text: tr("Press OK to see its streams.", "OK pour voir ses lives.").into(),
            poster: twitch::large(&g.box_art),
            ..Default::default()
        }
    }
}

impl App {
    pub fn new(ui: &TwitchWindow, sdk: Option<&'static matte_sdk::App>, dir: Option<PathBuf>) -> App {
        let m_buttons = Rc::new(VecModel::default());
        let m_cards = Rc::new(VecModel::default());
        let m_shelves = Rc::new(VecModel::default());
        ui.set_buttons(ModelRc::from(m_buttons.clone()));
        ui.set_cards(ModelRc::from(m_cards.clone()));
        ui.set_shelves(ModelRc::from(m_shelves.clone()));
        ui.global::<Lang>().set_french(lang::french());
        App {
            sdk,
            ui: ui.as_weak(),
            twitch: Twitch::default(),
            follows: dir.as_deref().map(Follows::load).unwrap_or_default(),
            quality: dir.as_deref().and_then(|d| Quality::from_label(&load(d, QUALITY_FILE))).unwrap_or_default(),
            language: dir.as_deref().and_then(|d| Language::from_kept(&load(d, LANGUAGE_FILE))).unwrap_or_default(),
            starting: None,
            positions: dir.as_deref().map(load_positions).unwrap_or_default(),
            playing: None,
            positions_saved: Instant::now(),
            pictures: Pictures::new(sdk.is_some()),
            pictures_due: false,
            stack: Vec::new(),
            query: String::new(),
            serial: 0,
            visible: true,
            pressed_at: Instant::now(),
            m_buttons,
            m_cards,
            m_shelves,
            m_rows: Vec::new(),
            dir,
        }
    }

    fn event(&mut self, e: Event) {
        match e {
            Event::Open(intent) => self.open(intent),
            Event::Visible(visible) => {
                self.visible = visible;
                self.refresh(REFRESH_BACK);
            }
            Event::Language(tag) => self.speak(&tag),
            // Keys and what is typed come on another connection than
            // `Open`: maybe before it.
            _ if self.stack.is_empty() => {}
            Event::Action(name) => self.action(&name),
            Event::Text(Some(text)) => self.search(text),
            _ => {}
        }
    }

    /// The box's language is now `tag`.
    fn speak(&mut self, tag: &str) {
        if !lang::set(tag) {
            return;
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.global::<Lang>().set_french(lang::french());
        }
        if self.stack.is_empty() {
            return;
        }
        // Their titles and why they failed were written with the answer.
        self.forget(|p| matches!(p.content, Content::Rows(_) | Content::Failed(_)));
        self.publish_begun();
        self.show();
    }

    /// Empty the pages that are `stale`: each asks Twitch again, now or
    /// when Back comes to it.
    fn forget(&mut self, stale: impl Fn(&Page) -> bool) {
        for page in self.stack.iter_mut().filter(|p| stale(p)) {
            (page.content, page.asked, page.row) = (Content::Loading, 0, 0);
            page.cols.clear();
        }
        if self.top().content == Content::Loading {
            self.load();
        }
    }

    /// Every `TICK`: a page left on screen is kept up to date.
    fn tick(&mut self) {
        if self.pressed_at.elapsed() > IDLE {
            self.refresh(REFRESH);
        }
    }

    /// Ask Twitch again for the top page if it asked longer than `age` ago.
    fn refresh(&mut self, age: Duration) {
        if self.visible && self.starting.is_none() && self.stack.last().is_some_and(|p| p.asked_at.elapsed() > age) {
            self.load();
            self.show();
        }
    }

    /// The start screen, or a link it handles: `twitch:<login>`,
    /// `twitch://channel/<login>`, `twitch:video/<id>`, or a twitch.tv
    /// address.
    fn open(&mut self, intent: Intent) {
        if self.stack.is_empty() {
            self.go_home();
            // It may have been closed before Home had the last video.
            self.publish_begun();
        }
        self.starting = None;
        let Intent::Uri(uri) = intent else { return self.show() };
        let rest = uri.trim_start_matches("twitch:").trim_start_matches("//").trim_start_matches("channel/");
        if let Some(id) = twitch::as_video(rest) {
            return self.watch_id(id);
        }
        match twitch::as_login(rest) {
            Some(login) if self.top().place == (Place::Channel { login: login.clone() }) => self.show(),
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
        let query = if place == Place::Search { self.query.clone() } else { String::new() };
        Page {
            content: if place == Place::Search && query.is_empty() { Content::Nothing } else { Content::Loading },
            place,
            serial: self.serial,
            asked: 0,
            asked_at: Instant::now(),
            query,
            choosing: None,
            zone: Zone::Rows,
            button: 0,
            row: 0,
            cols: Vec::new(),
        }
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
            // A channel may have been followed meanwhile, or another
            // language chosen.
            if self.stack.len() == 1 || self.top().content == Content::Loading {
                self.load();
            } else {
                self.refresh(REFRESH);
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
        self.serial += 1;
        let asked = self.serial;
        let twitch = self.twitch.clone();
        let mut ask = Ask { follows: self.follows.logins().to_vec(), query: String::new(), language: self.language, positions: self.positions.clone() };
        let headless = self.sdk.is_none();
        let page = self.top_mut();
        (page.asked, page.asked_at) = (asked, Instant::now());
        if headless {
            return; // the demo fills it
        }
        match page.place {
            Place::Search if page.query.is_empty() => return,
            Place::Home if ask.follows.is_empty() => {
                page.content = Content::Home(Vec::new());
                return;
            }
            _ => {}
        }
        if matches!(page.content, Content::Failed(_) | Content::Nothing) {
            page.content = Content::Loading;
        }
        ask.query = page.query.clone();
        let place = page.place.clone();
        std::thread::spawn(move || {
            let content = fetch(&twitch, place, &ask).unwrap_or_else(|e| {
                log::warn!("twitch: {e:?}");
                Content::Failed(sentence(&e.to_string()))
            });
            later(move |a| a.loaded(asked, content));
        });
        slint::Timer::single_shot(PATIENCE, move || with(|a| a.waited(asked)));
    }

    /// Question `asked` has waited for `PATIENCE`. Its answer is still
    /// taken if it comes.
    fn waited(&mut self, asked: u64) {
        if self.stack.iter().any(|p| p.asked == asked && p.content == Content::Loading) {
            let e = twitch::Error::Http(matte_http::Error::Network("no answer yet".into()));
            self.loaded(asked, Content::Failed(sentence(&e.to_string())));
        }
    }

    /// The answer to question `asked`.
    pub fn loaded(&mut self, asked: u64, content: Content) {
        let on_top = self.top().asked == asked;
        let button = self.focused_button();
        let Some(page) = self.stack.iter_mut().find(|p| p.asked == asked) else { return };
        let first = matches!(page.content, Content::Loading | Content::Failed(_));
        if !first && matches!(content, Content::Failed(_)) {
            return; // what it shows is better than an error
        }
        page.update(content);
        if !on_top {
            return;
        }
        let untouched = match page.place {
            Place::Home => page.zone == Zone::Buttons && page.button == 0,
            Place::Channel { .. } | Place::Live | Place::Game { .. } => page.zone != Zone::Search,
            Place::Search => !page.rows().is_empty(),
            _ => false,
        };
        if first && untouched {
            self.focus_first();
        } else if let Some(i) = button.and_then(|label| self.buttons().iter().position(|(b, _)| b.label == label)) {
            self.top_mut().button = i;
        }
        self.show();
    }

    /// Which of the buttons has the focus, to find it again after they
    /// changed.
    fn focused_button(&self) -> Option<SharedString> {
        let page = self.top();
        let focused = (page.zone == Zone::Buttons).then(|| self.buttons().into_iter().nth(page.button))?;
        focused.map(|(b, _)| b.label)
    }

    fn buttons(&self) -> Vec<(PageButton, Target)> {
        let icons = self.ui.upgrade().map(|u| {
            let i = u.global::<Icons>();
            (i.get_play(), i.get_star(), i.get_check(), i.get_search(), i.get_tv(), i.get_grid(), i.get_monitor(), i.get_restart(), i.get_subtitles())
        });
        let (play, star, check, search, tv, grid, monitor, restart, subtitles) = icons.unwrap_or_default();
        let b = |label: &str, icon: &SharedString, primary| PageButton { label: label.into(), icon: icon.clone(), primary };
        let page = self.top();
        if let Some(choice) = page.choosing {
            let none = SharedString::default();
            let one = |label: &str, chosen: bool| b(label, if chosen { &check } else { &none }, false);
            return match choice {
                Choice::Quality => Quality::ALL.into_iter().map(|q| (one(q.label(), q == self.quality), Target::Quality(q))).collect(),
                Choice::Language => Language::ALL.into_iter().map(|l| (one(l.label(), l == self.language), Target::Language(l))).collect(),
            };
        }
        let mut out = Vec::new();
        if matches!(page.content, Content::Failed(_)) {
            out.push((b(tr("Try again", "Réessayer"), &restart, true), Target::Retry));
        }
        match (&page.place, &page.content) {
            (Place::Home, _) => {
                if self.positions.iter().any(|(_, ms)| *ms > RESUME_MARGIN_MS) {
                    out.push((b(tr("Resume", "Reprendre"), &play, false), Target::Open(Place::Resume)));
                }
                out.extend([
                    (b(tr("Popular streams", "Lives populaires"), &tv, false), Target::Open(Place::Live)),
                    (b(tr("Categories", "Catégories"), &grid, false), Target::Open(Place::Games)),
                    (b(tr("Search", "Rechercher"), &search, false), Target::Add),
                ]);
            }
            (Place::Live | Place::Game { .. }, Content::Rows(_)) => {
                let l = self.language.label();
                let label = tr(format!("Language: {l}"), format!("Langue : {l}"));
                out.push((b(&label, &subtitles, false), Target::Choices(Choice::Language)));
            }
            (Place::Channel { login }, Content::Missing) if self.follows.contains(login) => {
                out.push((b(tr("Unfollow", "Ne plus suivre"), &check, false), Target::Follow(login.clone())));
            }
            (Place::Channel { login }, Content::Channel(p)) => {
                if let Some(s) = &p.channel.live {
                    out.push((b(tr("Watch live", "Regarder le live"), &play, true), Target::Watch(s.clone())));
                }
                let followed = self.follows.contains(login);
                out.push((
                    if followed { b(tr("Following", "Suivie"), &check, false) } else { b(tr("Follow", "Suivre"), &star, false) },
                    Target::Follow(login.clone()),
                ));
                let q = self.quality.label();
                let label = tr(format!("Quality: {q}"), format!("Qualité : {q}"));
                out.push((b(&label, &monitor, false), Target::Choices(Choice::Quality)));
            }
            _ => {}
        }
        out
    }

    fn rows(&self) -> Vec<(String, Vec<Target>)> {
        self.top().rows()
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
        let lives = matches!(page.place, Place::Live | Place::Game { .. }) && r > 0;
        page.zone = if home || b == 0 || lives { Zone::Rows } else { Zone::Buttons };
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

    /// Back from the choices to the buttons, on the one that opened them.
    fn close_choice(&mut self) {
        if let Some(choice) = self.top_mut().choosing.take() {
            let at = self.buttons().iter().position(|(_, t)| *t == Target::Choices(choice));
            self.top_mut().button = at.unwrap_or(0);
        }
    }

    pub fn action(&mut self, name: &str) {
        self.pressed_at = Instant::now();
        if self.starting.is_some() {
            if name == "back" {
                self.starting = None;
                self.show();
            }
            return;
        }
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
                    Some(t @ Target::Item(Item::Video(_) | Item::Clip(_))) => self.press(t),
                    _ => {}
                }
                return;
            }
            (Zone::Buttons, "play" | "play-pause") => {
                if let Content::Channel(ChannelPage { channel: Channel { live: Some(s), .. }, .. }) = &page.content {
                    let s = s.clone();
                    self.watch(s);
                }
                return;
            }
            (_, "back") if page.choosing.is_some() => self.close_choice(),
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
        if self.top().zone != Zone::Buttons {
            self.close_choice();
        }
        self.show();
    }

    fn press(&mut self, t: Target) {
        match t {
            Target::Item(Item::Live(s)) => self.push(Place::Channel { login: s.login }),
            Target::Item(Item::Channel(c)) => self.push(Place::Channel { login: c.login }),
            Target::Item(Item::Game(g)) => self.push(Place::Game { name: g.name, display: g.display }),
            Target::Item(Item::Video(v)) => self.watch_video(v),
            Target::Item(Item::Clip(c)) => self.watch_clip(c),
            Target::Open(place) => self.push(place),
            Target::Watch(s) => self.watch(s),
            Target::Follow(login) => {
                let now = self.follows.toggle(&login);
                self.toast(match now {
                    true => tr("Following: it is on the home page", "Chaîne suivie : elle est sur l'accueil"),
                    false => tr("You no longer follow this channel", "Tu ne suis plus cette chaîne"),
                });
                self.show();
            }
            Target::Choices(choice) => {
                let at = match choice {
                    Choice::Quality => Quality::ALL.iter().position(|q| *q == self.quality),
                    Choice::Language => Language::ALL.iter().position(|l| *l == self.language),
                };
                let page = self.top_mut();
                (page.choosing, page.button) = (Some(choice), at.unwrap_or(0));
                self.show();
            }
            Target::Quality(quality) => {
                self.quality = quality;
                self.keep(QUALITY_FILE, quality.label());
                self.close_choice();
                self.show();
            }
            Target::Language(language) => {
                self.close_choice();
                if std::mem::replace(&mut self.language, language) != language {
                    self.keep(LANGUAGE_FILE, language.kept());
                    self.forget(|p| matches!(p.place, Place::Live | Place::Game { .. }));
                }
                self.show();
            }
            Target::Retry => {
                self.load();
                self.show();
            }
            Target::Add => {
                self.push(Place::Search);
                self.keyboard();
            }
        }
    }

    /// Keep a choice for the next runs.
    fn keep(&self, file: &str, choice: &str) {
        if let Some(dir) = &self.dir {
            if let Err(e) = files::write(&dir.join(file), choice.as_bytes()) {
                log::warn!("twitch: keeping the {file}: {e}");
            }
        }
    }

    fn keyboard(&self) {
        let Some(sdk) = self.sdk else { return };
        let r = sdk.request_text_with(&matte_sdk::RequestText {
            title: tr("Search Twitch", "Rechercher sur Twitch").into(),
            max_length: 64,
            secret: false,
            subtitle: Some(tr("The name of a channel or a category", "Le nom d'une chaîne ou d'une catégorie").into()),
            initial: (!self.query.is_empty()).then(|| self.query.clone()),
            min_length: Some(1),
            done_label: Some(tr("Search", "Rechercher").into()),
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
        self.query = text.clone();
        if self.top().place != Place::Search {
            return self.push(Place::Search);
        }
        let page = self.top_mut();
        (page.query, page.content, page.zone, page.row) = (text, Content::Loading, Zone::Search, 0);
        page.cols.clear();
        self.load();
        self.show();
    }

    /// Something is about to be asked to play: the number of the request,
    /// unless one is under way.
    fn start(&mut self, what: String) -> Option<u64> {
        if self.sdk.is_none() || self.starting.is_some() {
            return None;
        }
        self.serial += 1;
        self.starting = Some((self.serial, what));
        self.show();
        Some(self.serial)
    }

    /// Request `id` has its answer: whether it is still wanted (Back
    /// gives it up).
    fn started(&mut self, id: u64) -> bool {
        let wanted = self.starting.as_ref().is_some_and(|(s, _)| *s == id);
        if wanted {
            self.starting = None;
            self.show();
        }
        wanted
    }

    /// Play a live channel with the system player.
    fn watch(&mut self, s: Stream) {
        let Some(id) = self.start(tr(format!("Starting {}'s stream...", s.name), format!("Lancement du live de {}...", s.name))) else { return };
        let (twitch, quality) = (self.twitch.clone(), self.quality);
        std::thread::spawn(move || {
            let url = twitch.live_url(&s.login, quality);
            later(move |a| match url {
                _ if !a.started(id) => {}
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
                Err(e) => a.toast_error(tr(format!("Couldn't play {}'s stream: {e}", s.name), format!("Impossible de lancer le live de {} : {e}", s.name))),
            });
        });
    }

    /// Play video `id`, from a link.
    fn watch_id(&mut self, id: String) {
        let Some(asked) = self.start(tr("Starting the video...", "Lancement de la vidéo...").into()) else { return };
        let twitch = self.twitch.clone();
        std::thread::spawn(move || {
            let video = twitch.videos(&[id]).map(|v| v.into_iter().next());
            later(move |a| match video {
                _ if !a.started(asked) => {}
                Ok(Some(v)) => a.watch_video(v),
                Ok(None) => a.toast_error(tr("This video is no longer on Twitch.", "Cette vidéo n'est plus sur Twitch.").into()),
                Err(e) => a.toast_error(tr(format!("Couldn't play the video: {e}"), format!("Impossible de lancer la vidéo : {e}"))),
            });
        });
    }

    fn watch_clip(&mut self, c: Clip) {
        let Some(id) = self.start(tr("Starting the clip...", "Lancement du clip...").into()) else { return };
        let (twitch, quality) = (self.twitch.clone(), self.quality);
        std::thread::spawn(move || {
            let url = twitch.clip_url(&c.slug, quality);
            later(move |a| match url {
                _ if !a.started(id) => {}
                Ok(url) => a.play(matte_sdk::player::Play {
                    url,
                    title: c.title,
                    subtitle: Some(join(&[c.channel, "Clip".into(), date(&c.created)])),
                    ..Default::default()
                }),
                Err(e) => a.toast_error(tr(format!("Couldn't play the clip: {e}"), format!("Impossible de lancer le clip : {e}"))),
            });
        });
    }

    fn watch_video(&mut self, v: Video) {
        let Some(id) = self.start(tr("Starting the video...", "Lancement de la vidéo...").into()) else { return };
        let (twitch, quality) = (self.twitch.clone(), self.quality);
        let start_ms = resume_at(&self.positions, &v.id, v.seconds);
        let cache = self.sdk.map(|_| PathBuf::from(CACHE));
        std::thread::spawn(move || {
            let extras = previews::fetch(&twitch, &v.id, cache);
            let url = twitch.video_url(&v.id, quality);
            let extras = if url.is_ok() { previews::wait(&extras, EXTRAS_PATIENCE) } else { Default::default() };
            later(move |a| match url {
                _ if !a.started(id) => {}
                Ok(url) => {
                    if let Some(at) = start_ms.map(clock) {
                        a.toast(&tr(format!("Resuming at {at}"), format!("Reprise à {at}")));
                    }
                    let playing = Some((v.id.clone(), url.clone()));
                    a.play(matte_sdk::player::Play {
                        url,
                        start_ms,
                        title: v.title.clone(),
                        subtitle: Some(join(&[v.channel.clone(), date(&v.published)])),
                        chapters: (!extras.chapters.is_empty()).then_some(extras.chapters),
                        trickplay: (!extras.previews.is_empty()).then_some(extras.previews),
                        about: Some(matte_sdk::player::About {
                            runtime_min: (v.seconds > 0).then_some((v.seconds / 60) as i64),
                            genres: (!v.game.is_empty()).then(|| vec![v.game.clone()]),
                            ..Default::default()
                        }),
                        ..Default::default()
                    });
                    a.playing = playing;
                }
                Err(e) => a.toast_error(tr(format!("Couldn't play the video: {e}"), format!("Impossible de lancer la vidéo : {e}"))),
            });
        });
    }

    fn play(&mut self, request: matte_sdk::player::Play) {
        self.playing = None;
        let Some(sdk) = self.sdk else { return };
        if let Err(e) = sdk.play(&request) {
            log::warn!("twitch: play: {e}");
            self.toast_error(tr("The player couldn't open.", "Le lecteur n'a pas pu s'ouvrir.").into());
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
        if ended || self.positions_saved.elapsed() > Duration::from_secs(15) {
            self.positions_saved = Instant::now();
            if let Some(dir) = &self.dir {
                save_positions(dir, &self.positions);
            }
        }
        if ended {
            self.publish_begun();
        }
    }

    /// Put the videos begun on Matte's Home, which keeps them while the
    /// app is closed.
    fn publish_begun(&self) {
        if self.sdk.is_none() {
            return;
        }
        let (twitch, positions) = (self.twitch.clone(), self.positions.clone());
        std::thread::spawn(move || {
            let videos = match twitch.videos(&last_begun(&positions, HOME_RESUMED)) {
                Ok(v) => v,
                Err(e) => return log::warn!("twitch: the videos begun, for Home: {e}"),
            };
            let picture = |v: &Video| format!("{HOME_PICTURE}{}.jpg", v.id);
            let wanted: Vec<String> = videos.iter().map(picture).collect();
            for old in std::fs::read_dir(CACHE).into_iter().flatten().flatten() {
                let name = old.file_name().to_string_lossy().into_owned();
                if name.starts_with(HOME_PICTURE) && !wanted.contains(&name) {
                    let _ = std::fs::remove_file(old.path());
                }
            }
            let items: Vec<matte_sdk::content::Item> = videos
                .into_iter()
                .filter_map(|v| {
                    let progress = progress(&positions, &v)?;
                    let path = Path::new(CACHE).join(picture(&v));
                    let kept = path.exists() || twitch.picture(&v.thumbnail, HOME_PICTURE_LIMIT).is_some_and(|b| files::write(&path, &b).is_ok());
                    Some(matte_sdk::content::Item {
                        uri: format!("twitch:video/{}", v.id),
                        id: v.id,
                        title: v.title.chars().take(120).collect(),
                        subtitle: Some(v.channel),
                        picture: kept.then(|| path.to_string_lossy().into_owned()),
                        progress: Some(progress.into()),
                        featured: None,
                    })
                })
                .collect();
            later(move |a| {
                let Some(sdk) = a.sdk else { return };
                let done = match items.is_empty() {
                    true => sdk.unpublish(HOME_ROW),
                    false => sdk.publish(&matte_sdk::content::Publish {
                        id: HOME_ROW.into(),
                        kind: matte_sdk::content::Kind::ContinueWatching,
                        title: Some(tr("Resume", "Reprendre").into()),
                        items,
                    }),
                };
                if let Err(e) = done {
                    log::warn!("twitch: the videos begun, on Home: {e}");
                }
            });
        });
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

    /// A picture came: the cards and the hero that show it, with the
    /// others that come at the same time.
    pub fn picture_arrived(&mut self) {
        if !std::mem::replace(&mut self.pictures_due, true) {
            slint::Timer::single_shot(PICTURES_TOGETHER, || {
                with(|a| {
                    a.pictures_due = false;
                    a.show_content();
                })
            });
        }
    }

    /// The hero and the cards, and the pictures they need: the hero's
    /// first, it is the largest on screen.
    fn show_content(&mut self) {
        self.pictures.start_over();
        self.show_hero();
        self.ask_pictures();
        self.show_cards();
    }

    /// Ask for the pictures of the cards on screen, and of those one move
    /// away: the focused row's first.
    fn ask_pictures(&mut self) {
        let (home, rows) = (self.on_home(), self.rows());
        let row = self.top().row;
        for i in [Some(row), Some(row + 1), Some(row + 2), row.checked_sub(1)].into_iter().flatten() {
            let Some((_, targets)) = rows.get(i) else { continue };
            let col = self.top().cols.get(i).copied().unwrap_or(0);
            for t in &targets[near(col, targets, home)] {
                let (url, size) = t.picture(home);
                self.pictures.get(url, size);
            }
        }
    }

    fn page_title(&self) -> String {
        let page = self.top();
        let at = match (&page.place, &page.content) {
            (Place::Home, _) => String::new(),
            (Place::Live, _) => tr("Popular streams", "Lives populaires").into(),
            (Place::Games, _) => tr("Categories", "Catégories").into(),
            (Place::Search, _) => tr("Search", "Rechercher").into(),
            (Place::Resume, _) => tr("Resume", "Reprendre").into(),
            (Place::Game { display, .. }, _) => format!("{} - {display}", tr("Categories", "Catégories")),
            (Place::Channel { .. }, Content::Channel(p)) => format!("{} - {}", tr("Channels", "Chaînes"), p.channel.name),
            (Place::Channel { login }, _) => format!("{} - {login}", tr("Channels", "Chaînes")),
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
            Some(Target::Item(Item::Video(v))) => return Hero::video(&v, resume_at(&self.positions, &v.id, v.seconds)),
            Some(Target::Item(Item::Clip(c))) => return Hero::clip(&c),
            _ => {}
        }
        if let Some(p) = channel {
            return Hero::channel(&p.channel, Some(p));
        }
        let (title, kicker) = match &page.place {
            Place::Live => tr(("Popular streams", "The most watched channels right now"), ("Lives populaires", "Les chaînes les plus regardées en ce moment")),
            Place::Games => tr(("Categories", "The most watched games and categories"), ("Catégories", "Les jeux et catégories les plus regardés")),
            Place::Search => ("", ""),
            Place::Resume => tr(("Resume", "The videos you started"), ("Reprendre", "Les vidéos que tu as commencées")),
            Place::Game { display, .. } => (display.as_str(), tr("The channels live in this category", "Les chaînes en direct dans cette catégorie")),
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
        ui.set_starting(self.starting.as_ref().map(|(_, what)| what.as_str()).unwrap_or_default().into());
        ui.set_home(home);
        ui.set_search_page(page.place == Place::Search);
        ui.set_query(page.query.as_str().into());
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
                    Content::Home(c) if c.is_empty() => {
                        tr("Add your favourite channels to find them here", "Ajoute tes chaînes préférées pour les retrouver ici").into()
                    }
                    Content::Home(c) => match c.iter().filter(|c| c.live.is_some()).count() {
                        0 => tr("None of your channels is live", "Aucune de tes chaînes n'est en direct").into(),
                        1 => tr("1 of your channels is live", "1 de tes chaînes est en direct").into(),
                        n => tr(format!("{n} of your channels are live"), format!("{n} de tes chaînes sont en direct")),
                    },
                    _ => String::new(),
                }
                .into(),
            );
        }
        let (busy, message, error) = match &page.content {
            Content::Loading => (true, String::new(), false),
            Content::Failed(why) => (false, why.clone(), true),
            Content::Missing => {
                let why = tr(
                    "This channel isn't on Twitch: it changed its name, or it is closed or banned.",
                    "Cette chaîne n'est pas sur Twitch : elle a changé de nom, ou elle est fermée ou bannie.",
                );
                (false, why.into(), false)
            }
            Content::Nothing => {
                let how = tr(
                    "Type the name of a channel or a category, or a twitch.tv address: the channels that are live come first.",
                    "Écris le nom d'une chaîne ou d'une catégorie, ou une adresse twitch.tv : les chaînes en direct viennent en premier.",
                );
                (false, how.into(), false)
            }
            Content::Rows(r) if r.iter().all(|r| r.items.is_empty()) => match page.place {
                Place::Search => (false, tr(format!("Nothing found for \"{}\".", page.query), format!("Rien trouvé pour \"{}\".", page.query)), false),
                Place::Resume => (false, tr("No video started.", "Aucune vidéo commencée.").into(), false),
                _ if self.language != Language::default() => {
                    let l = self.language.label();
                    let nobody = tr(
                        format!("Nobody is live here in this language ({l}) right now."),
                        format!("Personne n'est en direct ici dans cette langue ({}) en ce moment.", l.to_lowercase()),
                    );
                    (false, nobody, false)
                }
                _ => (false, tr("Nobody is live here right now.", "Personne n'est en direct ici en ce moment.").into(), false),
            },
            Content::Channel(p) if p.videos.is_empty() && p.clips.is_empty() => {
                (false, tr("This channel has no videos to watch.", "Cette chaîne n'a pas de vidéos à revoir.").into(), false)
            }
            _ => (false, String::new(), false),
        };
        ui.set_busy(busy);
        ui.set_message(message.into());
        ui.set_error(error);
        let buttons: Vec<PageButton> = self.buttons().into_iter().map(|(b, _)| b).collect();
        update_model(&self.m_buttons, buttons);
        self.show_content();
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

    fn card(&self, t: &Target, home: bool) -> Card {
        let mut card = Card::default();
        match t {
            Target::Item(Item::Channel(c)) if home => {
                card.title = c.name.as_str().into();
                card.line1 = match &c.live {
                    Some(s) if !s.game.is_empty() => s.game.as_str().into(),
                    Some(s) => viewers(s.viewers).into(),
                    None if c.missing => tr("Not found", "Introuvable").into(),
                    None => tr("Offline", "Hors ligne").into(),
                };
                card.live = c.live.is_some();
            }
            Target::Add => {
                card.title = tr("Add a channel", "Ajouter une chaîne").into();
                card.add = true;
            }
            Target::Item(Item::Live(s) | Item::Channel(Channel { live: Some(s), .. })) => {
                (card.title, card.line1, card.badge, card.live) = (s.name.as_str().into(), s.game.as_str().into(), viewers(s.viewers).into(), true);
            }
            Target::Item(Item::Channel(c)) => (card.title, card.line1, card.round) = (c.name.as_str().into(), followers(c.followers).into(), true),
            Target::Item(Item::Game(g)) => (card.title, card.line1) = (g.display.as_str().into(), viewers(g.viewers).into()),
            Target::Item(Item::Video(v)) => {
                (card.title, card.badge) = (v.title.as_str().into(), length(v.seconds).into());
                card.line1 = if self.top().place == Place::Resume { v.channel.as_str().into() } else { date(&v.published).into() };
                card.progress = progress(&self.positions, v).unwrap_or(0.0);
            }
            Target::Item(Item::Clip(c)) => {
                (card.title, card.line1, card.badge) = (c.title.as_str().into(), views(c.views).into(), format!("{} s", c.seconds).into());
            }
            _ => {}
        }
        card.mono = mono(&card.title).into();
        let (url, size) = t.picture(home);
        if let Some(p) = self.pictures.peek(url, size) {
            card.picture = p;
            card.has_picture = true;
        }
        card
    }
}

/// Which cards of a row are on screen, or one or two moves from it, its
/// focus on `col`: a row scrolls to it, but not past its last card.
/// Home's circles scroll to keep it in the middle.
fn near(col: usize, targets: &[Target], home: bool) -> Range<usize> {
    let len = targets.len();
    let (first, last) = if home {
        (col.saturating_sub(TALL_SHOWN), col + TALL_SHOWN)
    } else {
        let shown = if targets.iter().any(|t| matches!(t, Target::Item(Item::Game(_)))) { TALL_SHOWN } else { WIDE_SHOWN };
        let left = col.min(len.saturating_sub(shown));
        (left.saturating_sub(2), left + shown + 1)
    };
    first.min(len)..(last + 1).min(len)
}

/// The followed channels Twitch didn't give, so that they can be seen and
/// taken off.
fn add_missing(c: &mut Vec<Channel>, follows: &[String]) {
    let missing: Vec<Channel> = follows
        .iter()
        .filter(|l| !c.iter().any(|c| c.login == **l))
        .map(|l| Channel { login: l.clone(), name: l.clone(), missing: true, ..Default::default() })
        .collect();
    c.extend(missing);
}

/// A capital and a full stop around what an error says.
fn sentence(text: &str) -> String {
    let mut c = text.chars();
    let first: String = c.next().map(|f| f.to_uppercase().collect()).unwrap_or_default();
    format!("{first}{}.", c.as_str())
}

/// What `App::keep` kept in `file`.
fn load(dir: &Path, file: &str) -> String {
    std::fs::read_to_string(dir.join(file)).unwrap_or_default()
}

fn load_positions(dir: &Path) -> Vec<(String, i64)> {
    let text = std::fs::read_to_string(dir.join(POSITIONS_FILE)).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let (id, ms) = l.split_once(' ')?;
            Some((id.to_string(), ms.trim().parse().ok()?))
        })
        .collect()
}

fn save_positions(dir: &Path, positions: &[(String, i64)]) {
    let text: String = positions.iter().map(|(id, ms)| format!("{id} {ms}\n")).collect();
    if let Err(e) = files::write(&dir.join(POSITIONS_FILE), text.as_bytes()) {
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

/// How much of `v` was watched, 0 to 1, if it can be resumed.
fn progress(positions: &[(String, i64)], v: &Video) -> Option<f32> {
    let ms = resume_at(positions, &v.id, v.seconds)?;
    (v.seconds > 0).then_some(ms as f32 / (v.seconds as f32 * 1000.0))
}

/// The ids of the `most` last videos left past their start, the last
/// watched first.
fn last_begun(positions: &[(String, i64)], most: usize) -> Vec<String> {
    positions.iter().rev().filter(|(_, ms)| *ms > RESUME_MARGIN_MS).take(most).map(|(id, _)| id.clone()).collect()
}

/// 1:02:03, or 2:03 under an hour.
fn clock(ms: i64) -> String {
    let s = ms / 1000;
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, m, s) => format!("{m}:{s:02}"),
        (h, m, s) => format!("{h}:{m:02}:{s:02}"),
    }
}

/// Live channels first, the most watched first; then the others by name,
/// those Twitch doesn't know last.
fn sort_followed(c: &mut [Channel]) {
    c.sort_by(|a, b| match (&a.live, &b.live) {
        (Some(x), Some(y)) => y.viewers.cmp(&x.viewers),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => (a.missing, a.name.to_lowercase()).cmp(&(b.missing, b.name.to_lowercase())),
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

/// A number: 1,234, 12.3K, 1.2M; the French way, 1 234, 12,3 k, 1,2 M.
pub fn short_number(n: u64) -> String {
    let one_decimal = |x: f64| {
        let s = format!("{x:.1}");
        s.trim_end_matches(".0").replace('.', tr(".", ","))
    };
    match n {
        0..=9_999 => {
            let s = n.to_string();
            if s.len() > 3 {
                format!("{}{}{}", &s[..s.len() - 3], tr(",", "\u{202f}"), &s[s.len() - 3..])
            } else {
                s
            }
        }
        // From 999 950 it would round to 1000 k.
        10_000..=999_949 => format!("{}{}", one_decimal(n as f64 / 1000.0), tr("K", "\u{202f}k")),
        _ => format!("{}{}", one_decimal(n as f64 / 1_000_000.0), tr("M", "\u{202f}M")),
    }
}

pub fn viewers(n: u64) -> String {
    match n {
        0 => String::new(),
        1 => tr("1 viewer", "1 spectateur").into(),
        n => format!("{} {}", short_number(n), tr("viewers", "spectateurs")),
    }
}

fn views(n: u64) -> String {
    match n {
        0 => String::new(),
        1 => tr("1 view", "1 vue").into(),
        n => format!("{} {}", short_number(n), tr("views", "vues")),
    }
}

fn followers(n: u64) -> String {
    match n {
        0 => String::new(),
        1 => "1 follower".into(),
        n => format!("{} followers", short_number(n)),
    }
}

/// A video's length: "2h 05m" or "2 h 05", "42 min".
pub fn length(seconds: u64) -> String {
    let (h, m) = (seconds / 3600, seconds % 3600 / 60);
    match (h, m) {
        (0, 0) => String::new(),
        (0, m) => format!("{m} min"),
        (h, m) => tr(format!("{h}h {m:02}m"), format!("{h} h {m:02}")),
    }
}

/// "2026-12-18T20:01:00Z" -> "18 Dec 2026", or "18/12/2026" in French.
/// English writes the month: 12/18 or 18/12, it depends on the country.
pub fn date(iso: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let d = iso.get(..10).unwrap_or_default();
    let p: Vec<&str> = d.split('-').collect();
    match p.as_slice() {
        [y, m, d] if y.len() == 4 => {
            let month = m.parse::<usize>().ok().and_then(|m| MONTHS.get(m.checked_sub(1)?)).unwrap_or(m);
            tr(format!("{} {month} {y}", d.trim_start_matches('0')), format!("{d}/{m}/{y}"))
        }
        _ => String::new(),
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Seconds since 1970 of a UTC date, "2026-12-18T20:01:00Z".
fn seconds(iso: &str) -> Option<i64> {
    let part = |r: Range<usize>| iso.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (part(0..4)?, part(5..7)?, part(8..10)?);
    // Years that start in March: the leap day is their last.
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + d - 1 - 719_468;
    Some(days * 86_400 + part(11..13)? * 3600 + part(14..16)? * 60 + part(17..19)?)
}

/// How long a live has been on: "live for 2h 05m".
fn since(iso: &str, now: i64) -> String {
    match seconds(iso).map(|s| now - s) {
        // More is a box whose clock isn't set.
        Some(s @ 60..=2_592_000) => format!("{} {}", tr("live for", "depuis"), length(s as u64)),
        _ => String::new(),
    }
}

/// How long until then, without the hour: an app doesn't know the box's
/// time zone.
fn within(iso: &str, now: i64) -> Option<String> {
    let s = seconds(iso)? - now;
    let days = (s + 43_200) / 86_400;
    match s {
        ..=0 | 31_536_000.. => None,
        1..=3599 => Some(format!("{} {} min", tr("in", "dans"), s / 60 + 1)),
        3600..=86_399 => Some(format!("{} {} h", tr("in", "dans"), (s + 1800) / 3600)),
        _ if days == 1 => Some(tr("in 1 day", "dans 1 jour").into()),
        _ => Some(tr(format!("in {days} days"), format!("dans {days} jours"))),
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
    fn numbers_read_as_the_language_writes_them() {
        assert_eq!([950, 1234, 12_340, 40_000, 999_950].map(short_number), ["950", "1,234", "12.3K", "40K", "1M"]);
        assert_eq!((viewers(1), viewers(1_260_000)), ("1 viewer".into(), "1.3M viewers".into()));
        lang::set("fr");
        assert_eq!(short_number(950), "950");
        assert_eq!(short_number(1234), "1\u{202f}234");
        assert_eq!(short_number(12_340), "12,3\u{202f}k");
        assert_eq!(short_number(40_000), "40\u{202f}k");
        assert_eq!(short_number(1_260_000), "1,3\u{202f}M");
        assert_eq!(short_number(999_949), "999,9\u{202f}k");
        assert_eq!(short_number(999_950), "1\u{202f}M");
        assert_eq!(viewers(1), "1 spectateur");
    }

    #[test]
    fn lengths_and_dates() {
        assert_eq!((length(42 * 60), length(2 * 3600 + 5 * 60)), ("42 min".into(), "2h 05m".into()));
        assert_eq!(["2026-12-18T20:01:00Z", "2026-01-02T00:00:00Z", "2026-13-02", ""].map(date), ["18 Dec 2026", "2 Jan 2026", "2 13 2026", ""]);
        lang::set("fr");
        assert_eq!(length(42 * 60), "42 min");
        assert_eq!(length(2 * 3600 + 5 * 60), "2 h 05");
        assert_eq!(date("2026-12-18T20:01:00Z"), "18/12/2026");
        assert_eq!(date(""), "");
    }

    #[test]
    fn the_choices_are_kept() {
        let dir = std::env::temp_dir().join(format!("matte-twitch-quality-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        headless::install();
        let ui = TwitchWindow::new().unwrap();
        let start = || App::new(&ui, None, Some(dir.clone()));
        let mut a = start();
        assert_eq!((a.quality, a.language), (Quality::Auto, Language::default()));
        a.go_home();
        let french = Language::from_kept("Français").unwrap();
        a.press(Target::Quality(Quality::P720));
        a.press(Target::Language(french));
        let a = start();
        assert_eq!((a.quality, a.language), (Quality::P720, french));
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
        add_missing(&mut c, &["0_gone".into(), "a".into()]);
        sort_followed(&mut c);
        assert_eq!(c.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["y", "x", "a", "b", "0_gone"]);
        assert!(c[4].missing);
    }

    /// An app in French on its Home, which reaches nothing: the test
    /// answers for Twitch.
    fn app(followed: &[&str]) -> (TwitchWindow, App) {
        lang::set("fr");
        headless::install();
        let ui = TwitchWindow::new().unwrap();
        let mut a = App::new(&ui, None, None);
        a.go_home();
        answer(&mut a, Content::Home(followed.iter().map(|l| channel(l)).collect()));
        (ui, a)
    }

    fn channel(login: &str) -> Channel {
        Channel { login: login.into(), name: login.into(), ..Default::default() }
    }

    fn lives(title: &str, logins: &[&str]) -> Row {
        Row {
            title: title.into(),
            items: logins.iter().map(|l| Item::Live(Stream { login: l.to_string(), name: l.to_string(), ..Default::default() })).collect(),
        }
    }

    fn answer(a: &mut App, content: Content) {
        let asked = a.top().asked;
        a.loaded(asked, content);
    }

    fn labels(a: &App) -> Vec<String> {
        a.buttons().iter().map(|(b, _)| b.label.to_string()).collect()
    }

    fn focused_login(a: &App) -> Option<String> {
        a.focused().and_then(|t| t.id().map(String::from))
    }

    #[test]
    fn keys_before_the_start_screen_do_nothing() {
        headless::install();
        let ui = TwitchWindow::new().unwrap();
        let mut a = App::new(&ui, None, None);
        for e in [Event::Visible(true), Event::Action("ok".into()), Event::Text(Some("a".into()))] {
            a.event(e);
        }
        a.event(Event::Open(Intent::Launch));
        assert!(a.on_home());
    }

    #[test]
    fn home_starts_on_the_followed_channels() {
        let (_ui, a) = app(&["a", "b"]);
        assert_eq!(focused_login(&a).as_deref(), Some("a"));
    }

    #[test]
    fn the_answer_to_an_older_question_is_dropped() {
        let (_ui, mut a) = app(&[]);
        a.search("first".into());
        let first = a.top().asked;
        a.search("second".into());
        answer(&mut a, Content::Rows(vec![lives("En direct", &["second"])]));
        a.loaded(first, Content::Rows(vec![lives("En direct", &["first"])]));
        assert_eq!(focused_login(&a).as_deref(), Some("second"));
    }

    #[test]
    fn a_page_keeps_what_it_shows_when_asking_again_fails() {
        let (_ui, mut a) = app(&["a"]);
        a.load();
        answer(&mut a, Content::Failed("no".into()));
        assert_eq!(focused_login(&a).as_deref(), Some("a"));
        assert_eq!(labels(&a), ["Lives populaires", "Catégories", "Rechercher"]);
    }

    #[test]
    fn a_page_that_failed_can_ask_again() {
        let (_ui, mut a) = app(&[]);
        a.push(Place::Live);
        answer(&mut a, Content::Failed("no".into()));
        assert_eq!(labels(&a), ["Réessayer"]);
        let before = a.top().asked;
        a.action("ok");
        assert_ne!(a.top().asked, before);
        a.top_mut().content = Content::Loading; // what `load` does on a box
        answer(&mut a, Content::Rows(vec![lives("Top", &["x"])]));
        assert_eq!(focused_login(&a).as_deref(), Some("x"));
    }

    #[test]
    fn a_late_answer_takes_the_place_of_the_error() {
        let (_ui, mut a) = app(&["a"]);
        a.push(Place::Live);
        let asked = a.top().asked;
        a.waited(asked);
        assert_eq!(labels(&a), ["Réessayer"]);
        a.loaded(asked, Content::Rows(vec![lives("Top", &["x"])]));
        assert_eq!(focused_login(&a).as_deref(), Some("x"));
        a.waited(asked);
        assert_eq!(labels(&a), ["Langue : Toutes"], "answered: nothing to ask again");
    }

    #[test]
    fn the_focus_follows_its_card_when_a_page_is_refreshed() {
        let (_ui, mut a) = app(&[]);
        a.push(Place::Live);
        answer(&mut a, Content::Rows(vec![lives("Top", &["a", "b", "c"]), lives("Chess", &["d", "e"])]));
        for key in ["down", "right"] {
            a.action(key);
        }
        assert_eq!(focused_login(&a).as_deref(), Some("e"));
        a.load();
        answer(&mut a, Content::Rows(vec![lives("Top", &["b", "a"]), lives("Art", &["z"]), lives("Chess", &["e", "d"])]));
        assert_eq!((focused_login(&a).as_deref(), a.top().row, a.top().col()), (Some("e"), 2, 0));
        a.load();
        answer(&mut a, Content::Rows(vec![lives("Top", &["b"])]));
        assert_eq!(focused_login(&a).as_deref(), Some("b"), "its row is gone: somewhere that exists");
    }

    #[test]
    fn a_button_keeps_the_focus_when_the_live_ends() {
        let (_ui, mut a) = app(&[]);
        a.push(Place::Channel { login: "a".into() });
        let live = Channel { live: Some(Stream::default()), ..channel("a") };
        answer(&mut a, Content::Channel(ChannelPage { channel: live, ..Default::default() }));
        assert_eq!(labels(&a), ["Regarder le live", "Suivre", "Qualité : Auto"]);
        a.action("right");
        a.load();
        answer(&mut a, Content::Channel(ChannelPage { channel: channel("a"), ..Default::default() }));
        a.action("ok");
        assert_eq!(labels(&a), ["Suivie", "Qualité : Auto"], "on Follow still");
    }

    #[test]
    fn a_button_of_home_keeps_the_focus_when_it_is_refreshed() {
        let (_ui, mut a) = app(&["a"]);
        for key in ["down", "right"] {
            a.action(key);
        }
        a.load();
        answer(&mut a, Content::Home(vec![channel("a"), channel("b")]));
        a.action("ok");
        assert_eq!(a.top().place, Place::Games);
    }

    #[test]
    fn a_quality_is_chosen_from_their_list() {
        let (_ui, mut a) = app(&[]);
        a.push(Place::Channel { login: "a".into() });
        answer(&mut a, Content::Channel(ChannelPage { channel: channel("a"), ..Default::default() }));
        for key in ["right", "ok", "right", "right", "right"] {
            a.action(key);
        }
        assert_eq!(labels(&a), Quality::ALL.map(Quality::label));
        a.action("ok");
        assert_eq!((a.quality, labels(&a)), (Quality::P720, vec!["Suivre".to_string(), "Qualité : 720p".into()]));
        for key in ["ok", "left", "back"] {
            a.action(key);
        }
        assert_eq!((a.quality, a.top().button, a.stack.len()), (Quality::P720, 1, 2), "Back changes nothing");
        a.action("ok");
        a.action("up");
        assert_eq!(labels(&a).len(), 2, "elsewhere: closed");
    }

    #[test]
    fn another_language_asks_again_for_the_lives_of_every_page() {
        let (_ui, mut a) = app(&["a"]);
        a.push(Place::Live);
        answer(&mut a, Content::Rows(vec![lives("Le top en ce moment", &["x", "y"])]));
        assert_eq!(focused_login(&a).as_deref(), Some("x"), "the lives first, not the button");
        a.push(Place::Game { name: "g".into(), display: "G".into() });
        answer(&mut a, Content::Rows(vec![lives("Les plus regardés", &["z"])]));
        assert_eq!(labels(&a), ["Langue : Toutes"]);
        for k in ["up", "ok"] {
            a.action(k);
        }
        assert_eq!(labels(&a).len(), Language::ALL.len());
        for k in ["right", "ok"] {
            a.action(k);
        }
        assert_eq!(a.top().content, Content::Loading);
        answer(&mut a, Content::Rows(vec![lives("Les plus regardés", &["f"])]));
        assert_eq!((labels(&a), focused_login(&a).as_deref()), (vec!["Langue : Français".to_string()], Some("f")));
        a.action("back");
        assert_eq!((&a.top().place, &a.top().content), (&Place::Live, &Content::Loading), "not in the language of before");
    }

    #[test]
    fn the_box_changes_its_language() {
        let (ui, mut a) = app(&["a"]);
        a.push(Place::Live);
        answer(&mut a, Content::Rows(vec![lives("Le top en ce moment", &["x"])]));
        a.push(Place::Channel { login: "a".into() });
        answer(&mut a, Content::Channel(ChannelPage { channel: channel("a"), ..Default::default() }));
        a.event(Event::Language("fr-FR".into()));
        assert!(ui.global::<Lang>().get_french());
        assert_eq!(labels(&a), ["Suivre", "Qualité : Auto"]);
        a.event(Event::Language("en".into()));
        assert!(!ui.global::<Lang>().get_french());
        assert_eq!(labels(&a), ["Follow", "Quality: Auto"], "the page stays, in English");
        a.action("back");
        assert_eq!((&a.top().place, &a.top().content), (&Place::Live, &Content::Loading), "its titles were French");
        a.action("back");
        assert_eq!((labels(&a), focused_login(&a).as_deref()), (vec!["Popular streams".into(), "Categories".into(), "Search".into()], Some("a")));
    }

    #[test]
    fn the_language_may_come_before_the_first_page() {
        headless::install();
        let ui = TwitchWindow::new().unwrap();
        let mut a = App::new(&ui, None, None);
        a.event(Event::Language("fr".into()));
        assert!(ui.global::<Lang>().get_french() && a.stack.is_empty());
    }

    #[test]
    fn choosing_the_same_language_keeps_the_page() {
        let (_ui, mut a) = app(&["a"]);
        a.push(Place::Live);
        answer(&mut a, Content::Rows(vec![lives("Le top en ce moment", &["x"])]));
        for k in ["up", "ok", "ok"] {
            a.action(k);
        }
        assert_eq!(labels(&a), ["Langue : Toutes"]);
        assert!(matches!(a.top().content, Content::Rows(_)));
    }

    #[test]
    fn no_live_in_a_language_leaves_the_way_to_another() {
        let (_ui, mut a) = app(&["a"]);
        a.push(Place::Live);
        answer(&mut a, Content::Rows(vec![lives("Le top en ce moment", &[])]));
        assert_eq!((labels(&a), a.top().zone), (vec!["Langue : Toutes".to_string()], Zone::Buttons));
    }

    #[test]
    fn home_offers_to_resume_once_a_video_was_begun() {
        let (_ui, mut a) = app(&["a"]);
        assert_eq!(labels(&a)[0], "Lives populaires");
        remember(&mut a.positions, "1", 1_000);
        assert_eq!(labels(&a)[0], "Lives populaires", "left at its start");
        remember(&mut a.positions, "2", 600_000);
        assert_eq!(labels(&a)[0], "Reprendre");
        for id in ["3", "4"] {
            remember(&mut a.positions, id, 900_000);
        }
        assert_eq!(last_begun(&a.positions, 2), ["4", "3"]);
        let v = |seconds| Video { id: "2".into(), seconds, ..Default::default() };
        assert_eq!(progress(&a.positions, &v(1200)), Some(0.5));
        assert_eq!(progress(&a.positions, &v(610)), None, "finished");
        assert_eq!(progress(&a.positions, &v(0)), None);
    }

    #[test]
    fn a_channel_shows_its_clips_under_its_videos() {
        let (_ui, mut a) = app(&["a"]);
        a.push(Place::Channel { login: "a".into() });
        let clips = vec![Clip { slug: "S".into(), ..Default::default() }];
        let page = |videos| Content::Channel(ChannelPage { channel: channel("a"), videos, clips: clips.clone(), next: None });
        answer(&mut a, page(Vec::new()));
        a.action("down");
        assert_eq!(focused_login(&a).as_deref(), Some("S"));
        answer(&mut a, page(vec![Video { id: "1".into(), ..Default::default() }]));
        assert_eq!((focused_login(&a).as_deref(), a.top().row), (Some("S"), 1), "still on the clip");
    }

    #[test]
    fn a_category_searched_by_its_name_comes_first() {
        let found = || Found { channels: vec![channel("minecraft")], games: vec![Game { display: "Minecraft".into(), ..Default::default() }] };
        let titles = |q: &str| found_rows(found(), q).into_iter().map(|r| r.title).collect::<Vec<_>>();
        assert_eq!(titles(" minecraft"), ["Categories", "Channels"]);
        assert_eq!(titles("minec"), ["Channels", "Categories"]);
        assert!(found_rows(Found::default(), "x").is_empty());
    }

    #[test]
    fn times_are_told_from_now() {
        assert_eq!(seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(seconds("2024-02-29T12:30:15Z"), Some(1_709_209_815));
        assert_eq!(seconds("2026-12-25T16:05:06.139Z"), Some(1_798_214_706));
        assert_eq!((seconds(""), seconds("bientôt, un jour prochain")), (None, None));
        let now = seconds("2026-12-25T17:00:00Z").unwrap();
        assert_eq!(since("2026-12-25T14:55:00Z", now), "live for 2h 05m");
        assert_eq!(within("2026-12-25T21:40:00Z", now).as_deref(), Some("in 5 h"));
        assert_eq!(within("2026-12-28T12:00:00Z", now).as_deref(), Some("in 3 days"));
        lang::set("fr");
        assert_eq!(since("2026-12-25T14:55:00Z", now), "depuis 2 h 05");
        assert_eq!(since("2026-12-25T18:00:00Z", now) + &since("", now) + &since("2001-01-01T00:00:00Z", now), "");
        for (at, told) in [
            ("2026-12-25T17:20:00Z", Some("dans 21 min")),
            ("2026-12-25T21:40:00Z", Some("dans 5 h")),
            ("2026-12-26T18:00:00Z", Some("dans 1 jour")),
            ("2026-12-28T12:00:00Z", Some("dans 3 jours")),
            ("2026-12-25T16:59:59Z", None),
        ] {
            assert_eq!(within(at, now).as_deref(), told, "{at}");
        }
    }

    #[test]
    fn a_channel_twitch_lost_can_be_unfollowed() {
        let (_ui, mut a) = app(&[]);
        a.follows.toggle("gone");
        a.push(Place::Channel { login: "gone".into() });
        answer(&mut a, Content::Missing);
        assert_eq!(labels(&a), ["Ne plus suivre"]);
        a.action("ok");
        assert!(a.follows.logins().is_empty() && a.buttons().is_empty());
        a.action("back");
        assert!(a.on_home());
    }

    #[test]
    fn each_search_page_keeps_what_it_looked_for() {
        let (_ui, mut a) = app(&[]);
        a.search("one".into());
        answer(&mut a, Content::Rows(vec![lives("En direct", &["x"])]));
        a.action("ok");
        a.search("two".into());
        a.action("back");
        a.action("back");
        assert_eq!((a.top().query.as_str(), a.query.as_str()), ("one", "two"));
    }

    #[test]
    fn back_gives_up_what_is_about_to_play() {
        let (_ui, mut a) = app(&["a"]);
        a.starting = Some((7, "...".into()));
        a.action("ok");
        assert!(a.on_home() && a.starting.is_some(), "nothing else meanwhile");
        a.action("back");
        assert!(!a.started(7), "its answer is dropped");
    }

    #[test]
    fn a_link_to_the_page_on_screen_adds_none() {
        let (_ui, mut a) = app(&[]);
        for uri in ["twitch:a", "twitch://channel/a", "https://www.twitch.tv/a", "https://www.twitch.tv/videos/1"] {
            a.open(Intent::Uri(uri.into()));
        }
        assert_eq!(a.stack.len(), 2);
        a.open(Intent::Uri("https://www.twitch.tv/directory".into()));
        a.open(Intent::Launch);
        assert_eq!(a.stack.len(), 2, "nothing the app shows: the page stays");
    }

    #[test]
    fn pictures_are_asked_for_what_is_near_the_screen() {
        let row = |n: usize| (0..n).map(|i| Target::Item(Item::Live(Stream { login: i.to_string(), ..Default::default() }))).collect::<Vec<_>>();
        assert_eq!(near(0, &row(16), false), 0..7);
        assert_eq!(near(8, &row(16), false), 6..15);
        assert_eq!(near(15, &row(16), false), 9..16, "the row stops at its last card");
        assert_eq!(near(0, &row(3), false), 0..3);
        assert_eq!(near(0, &[], false), 0..0);
        assert_eq!(near(20, &row(100), true), 12..29);
    }
}
