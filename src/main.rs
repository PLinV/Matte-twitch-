//! Twitch for Matte: the channels the viewer follows, the most watched
//! lives, the categories and the channels' past broadcasts, played with
//! the system's player.
//!
//! One window (ui/main.slint), in the spirit of the Jellyfin app's
//! pickers. Home shows the followed channels as big circles and three
//! pills (Popular lives, Categories, Search); every other page is pushed
//! on a stack over it, and Back goes down it. The focus lives here and
//! goes to the UI as properties. Everything that reaches Twitch runs on a
//! thread of its own; its answer comes back to the UI thread with
//! `slint::invoke_from_event_loop`.

mod follows;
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
use twitch::{Channel, ChannelPage, Game, Stream, Twitch, Video};

slint::include_modules!();

/// The app's folder in its container: kept until it is removed.
const DATA: &str = "/data";
/// Wide cards a row, tall ones a row (ui/main.slint's `Grid`).
const WIDE_COLUMNS: usize = 5;
const TALL_COLUMNS: usize = 8;
/// On-screen sizes, in logical pixels, of what pictures are made for.
pub const WIDE_PICTURE: (u32, u32) = (320, 180);
pub const TALL_PICTURE: (u32, u32) = (188, 251);
pub const AVATAR: (u32, u32) = (180, 180);

#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    /// The followed channels, and the way to everything else.
    Home,
    /// The most watched lives.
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

/// What a page has to show.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Loading,
    Failed(String),
    Streams(Vec<Stream>),
    Games(Vec<Game>),
    Channels(Vec<Channel>),
    Channel(ChannelPage),
    /// Search before anything was typed.
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Zone {
    Buttons,
    /// The cards; Home's circles.
    Grid,
}

#[derive(Debug, Clone)]
pub struct Page {
    pub place: Place,
    pub content: Content,
    /// Tells this page's answers from an older page's.
    serial: u64,
    zone: Zone,
    button: usize,
    grid: usize,
}

/// What a card or a button does.
#[derive(Debug, Clone, PartialEq)]
enum Target {
    /// A live channel: OK opens its page, Play plays it.
    Live(Stream),
    Game(Game),
    Channel(Channel),
    Video {
        video: Video,
        channel: String,
    },
    Watch(Stream),
    Follow(String),
    Open(Place),
    /// Home's "Add a channel": Search, with the keyboard up.
    Add,
    Search,
}

pub struct App {
    sdk: Option<&'static matte_sdk::App>,
    ui: slint::Weak<TwitchWindow>,
    twitch: Twitch,
    follows: Follows,
    pictures: Pictures,
    stack: Vec<Page>,
    query: String,
    serial: u64,
    m_buttons: Rc<VecModel<PageButton>>,
    m_cards: Rc<VecModel<Card>>,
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
    let ui = TwitchWindow::new().expect("window");
    ui.set_reduce_motion(false);
    let m_buttons = Rc::new(VecModel::default());
    let m_cards = Rc::new(VecModel::default());
    ui.set_buttons(ModelRc::from(m_buttons.clone()));
    ui.set_cards(ModelRc::from(m_cards.clone()));
    let follows = match &headless {
        Some(_) => Follows::in_memory(Vec::new()),
        None => Follows::load(std::path::Path::new(DATA)),
    };
    let app = App {
        sdk,
        ui: ui.as_weak(),
        twitch: Twitch::default(),
        follows,
        pictures: Pictures::new(headless.is_none()),
        stack: Vec::new(),
        query: String::new(),
        serial: 0,
        m_buttons,
        m_cards,
    };
    APP.with(|a| *a.borrow_mut() = Some(app));
    if let Some(run) = headless {
        ui.show().expect("show");
        with(|a| headless::stage(a, &run));
        headless::shoot(&ui, &run.shot);
        return;
    }
    platform::on_event(|e| with(|a| a.event(e)));
    ui.show().expect("show");
    if let Err(e) = slint::run_event_loop() {
        log::error!("{e}");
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
        Page { place, content, serial: self.serial, zone: Zone::Grid, button: 0, grid: 0 }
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
                self.top_mut().content = Content::Channels(Vec::new());
                return;
            }
            _ => {}
        }
        if matches!(self.top().content, Content::Failed(_) | Content::Nothing) {
            self.top_mut().content = Content::Loading;
        }
        std::thread::spawn(move || {
            let content = match place {
                Place::Home => twitch.channels(&follows).map(|mut c| {
                    sort_followed(&mut c);
                    Content::Channels(c)
                }),
                Place::Live => twitch.top_streams().map(Content::Streams),
                Place::Games => twitch.top_games().map(Content::Games),
                Place::Search => twitch.search(&query).map(Content::Channels),
                Place::Game { name, .. } => twitch.game_streams(&name).map(Content::Streams),
                Place::Channel { login } => twitch.channel_page(&login).map(|p| match p {
                    Some(p) => Content::Channel(p),
                    None => Content::Failed(format!("Il n'y a pas de chaîne « {login} » sur Twitch.")),
                }),
            };
            let content = content.unwrap_or_else(|e| {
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
            self.keep_focus_inside();
            self.show();
        }
    }

    fn buttons(&self) -> Vec<(PageButton, Target)> {
        let icons = self.ui.upgrade().map(|u| {
            let i = u.global::<Icons>();
            (i.get_play(), i.get_star(), i.get_check(), i.get_search(), i.get_tv(), i.get_grid())
        });
        let (play, star, check, search, tv, grid) = icons.unwrap_or_default();
        let b = |label: &str, icon: &SharedString, primary| PageButton { label: label.into(), icon: icon.clone(), primary };
        let page = self.top();
        match (&page.place, &page.content) {
            (Place::Home, _) => vec![
                (b("Lives populaires", &tv, false), Target::Open(Place::Live)),
                (b("Catégories", &grid, false), Target::Open(Place::Games)),
                (b("Rechercher", &search, false), Target::Open(Place::Search)),
            ],
            (Place::Channel { login }, content) => {
                let mut out = Vec::new();
                if let Content::Channel(ChannelPage { channel: Channel { live: Some(s), .. }, .. }) = content {
                    out.push((b("Regarder le live", &play, true), Target::Watch(s.clone())));
                }
                if matches!(content, Content::Channel(_)) {
                    let followed = self.follows.contains(login);
                    out.push((if followed { b("Suivie", &check, false) } else { b("Suivre", &star, false) }, Target::Follow(login.clone())));
                }
                out
            }
            (Place::Search, _) => {
                let label = if self.query.is_empty() { "Écrire le nom d'une chaîne".to_string() } else { format!("« {} »", self.query) };
                vec![(b(&label, &search, false), Target::Search)]
            }
            _ => Vec::new(),
        }
    }

    /// The cards of the top page, and what each does.
    fn cards(&self) -> Vec<Target> {
        let page = self.top();
        let mut out: Vec<Target> = match &page.content {
            Content::Streams(s) => s.iter().cloned().map(Target::Live).collect(),
            Content::Games(g) => g.iter().cloned().map(Target::Game).collect(),
            Content::Channels(c) => c.iter().cloned().map(Target::Channel).collect(),
            Content::Channel(p) => p.videos.iter().cloned().map(|video| Target::Video { video, channel: p.channel.name.clone() }).collect(),
            _ => Vec::new(),
        };
        if page.place == Place::Home && !matches!(page.content, Content::Loading) {
            out.push(Target::Add);
        }
        out
    }

    fn tall(&self) -> bool {
        matches!(self.top().content, Content::Games(_))
    }

    fn columns(&self) -> usize {
        match (self.on_home(), self.tall()) {
            (true, _) => usize::MAX, // one row
            (_, true) => TALL_COLUMNS,
            _ => WIDE_COLUMNS,
        }
    }

    fn focus_first(&mut self) {
        let (b, c, home) = (self.buttons().len(), self.cards().len(), self.on_home());
        let page = self.top_mut();
        page.zone = if home || b == 0 { Zone::Grid } else { Zone::Buttons };
        if page.zone == Zone::Grid && c == 0 && b > 0 {
            page.zone = Zone::Buttons;
        }
        page.button = 0;
        page.grid = 0;
    }

    /// After new content: the focus where something is.
    fn keep_focus_inside(&mut self) {
        let (b, c) = (self.buttons().len(), self.cards().len());
        let page = self.top_mut();
        page.button = page.button.min(b.saturating_sub(1));
        page.grid = page.grid.min(c.saturating_sub(1));
        match page.zone {
            Zone::Buttons if b == 0 && c > 0 => page.zone = Zone::Grid,
            Zone::Grid if c == 0 && b > 0 => page.zone = Zone::Buttons,
            _ => {}
        }
    }

    pub fn action(&mut self, name: &str) {
        let (b, c, cols, home) = (self.buttons().len(), self.cards().len(), self.columns(), self.on_home());
        let depth = self.stack.len();
        let page = self.top_mut();
        match (page.zone, name) {
            (Zone::Buttons, "left") => page.button = page.button.saturating_sub(1),
            (Zone::Buttons, "right") => page.button = (page.button + 1).min(b.saturating_sub(1)),
            (Zone::Buttons, "up") if home && c > 0 => page.zone = Zone::Grid,
            (Zone::Buttons, "down") if !home && c > 0 => page.zone = Zone::Grid,
            (Zone::Buttons, "ok") => {
                let i = page.button;
                if let Some((_, t)) = self.buttons().into_iter().nth(i) {
                    self.press(t);
                }
                return;
            }
            (Zone::Grid, "left") => {
                if !page.grid.is_multiple_of(cols) {
                    page.grid -= 1;
                }
            }
            (Zone::Grid, "right") => {
                if page.grid % cols + 1 < cols && page.grid + 1 < c {
                    page.grid += 1;
                }
            }
            (Zone::Grid, "down") if home => {
                if b > 0 {
                    page.zone = Zone::Buttons;
                }
            }
            (Zone::Grid, "down") => {
                if page.grid + cols < c {
                    page.grid += cols;
                } else if page.grid / cols < c.saturating_sub(1) / cols {
                    page.grid = c - 1; // the last row is shorter
                }
            }
            (Zone::Grid, "up") => {
                if !home && page.grid >= cols {
                    page.grid -= cols;
                } else if !home && b > 0 {
                    page.zone = Zone::Buttons;
                }
            }
            (Zone::Grid, "ok") => {
                if let Some(t) = self.cards().into_iter().nth(self.top().grid) {
                    self.press(t);
                }
                return;
            }
            (Zone::Grid, "play" | "play-pause") => {
                match self.cards().into_iter().nth(self.top().grid) {
                    Some(Target::Live(s)) => self.watch(s),
                    Some(Target::Channel(Channel { live: Some(s), .. })) => self.watch(s),
                    Some(t @ Target::Video { .. }) => self.press(t),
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
            Target::Live(s) => self.push(Place::Channel { login: s.login }),
            Target::Channel(c) => self.push(Place::Channel { login: c.login }),
            Target::Game(g) => self.push(Place::Game { name: g.name, display: g.display }),
            Target::Open(place) => self.push(place),
            Target::Watch(s) => self.watch(s),
            Target::Video { video, channel } => self.watch_video(video, channel),
            Target::Follow(login) => {
                let now = self.follows.toggle(&login);
                self.toast(if now { "Chaîne suivie : elle est sur l'accueil" } else { "Tu ne suis plus cette chaîne" });
                self.show();
            }
            Target::Add => {
                self.push(Place::Search);
                self.keyboard();
            }
            Target::Search => self.keyboard(),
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
        self.top_mut().content = Content::Loading;
        self.load();
        self.top_mut().zone = Zone::Buttons;
        self.show();
    }

    /// Play a live channel with the system player.
    fn watch(&mut self, s: Stream) {
        if self.sdk.is_none() {
            return;
        }
        let twitch = self.twitch.clone();
        std::thread::spawn(move || {
            let url = twitch.live_url(&s.login);
            later(move |a| match url {
                Ok(url) => {
                    let subtitle = [s.game.clone(), viewers(s.viewers)].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
                    a.play(matte_sdk::player::Play {
                        url,
                        title: s.name.clone(),
                        subtitle: Some(subtitle),
                        about: Some(matte_sdk::player::About {
                            title: Some(s.title.clone()),
                            overview: Some(s.title.clone()),
                            genres: (!s.game.is_empty()).then(|| vec![s.game.clone()]),
                            ..Default::default()
                        }),
                        ..Default::default()
                    });
                }
                Err(e) => a.toast_error(format!("Impossible de lancer le live de {} : {e}", s.name)),
            });
        });
    }

    fn watch_video(&mut self, v: Video, channel: String) {
        if self.sdk.is_none() {
            return;
        }
        let twitch = self.twitch.clone();
        std::thread::spawn(move || {
            let url = twitch.video_url(&v.id);
            later(move |a| match url {
                Ok(url) => a.play(matte_sdk::player::Play {
                    url,
                    title: v.title.clone(),
                    subtitle: Some([channel, date(&v.published)].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ")),
                    about: Some(matte_sdk::player::About {
                        runtime_min: (v.seconds > 0).then_some((v.seconds / 60) as i64),
                        genres: (!v.game.is_empty()).then(|| vec![v.game.clone()]),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                Err(e) => a.toast_error(format!("Impossible de lancer la vidéo : {e}")),
            });
        });
    }

    fn play(&mut self, request: matte_sdk::player::Play) {
        let Some(sdk) = self.sdk else { return };
        if let Err(e) = sdk.play(&request) {
            log::warn!("twitch: play: {e}");
            self.toast_error("Le lecteur n'a pas pu ouvrir ce live.".into());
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

    /// A picture came: the cards that show it.
    pub fn picture_arrived(&mut self) {
        self.show_cards();
        self.show_avatar();
    }

    /// Put the top page on screen.
    pub fn show(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        self.pictures.set_scale(ui.window().scale_factor());
        let page = self.top().clone();
        ui.set_home(page.place == Place::Home);
        ui.set_zone(match page.zone {
            Zone::Buttons => 1,
            Zone::Grid => 2,
        });
        ui.set_button_index(page.button as i32);
        ui.set_grid_index(page.grid as i32);
        ui.set_page_key(SharedString::from(format!("{}", page.serial)));
        let (mut info, mut grid_title, mut live) = (String::new(), String::new(), false);
        let heading = match &page.place {
            Place::Home => {
                info = match &page.content {
                    Content::Channels(c) if c.is_empty() => "Ajoute tes chaînes préférées pour les retrouver ici".into(),
                    Content::Channels(c) => match c.iter().filter(|c| c.live.is_some()).count() {
                        0 => "Aucune de tes chaînes n'est en direct".into(),
                        1 => "1 de tes chaînes est en direct".into(),
                        n => format!("{n} de tes chaînes sont en direct"),
                    },
                    _ => String::new(),
                };
                "Twitch".to_string()
            }
            Place::Live => {
                info = "Les chaînes les plus regardées en ce moment".into();
                "Lives populaires".into()
            }
            Place::Games => {
                info = "Les jeux et catégories les plus regardés".into();
                "Catégories".into()
            }
            Place::Search => {
                info = "Trouve une chaîne par son nom".into();
                "Rechercher".into()
            }
            Place::Game { display, .. } => {
                info = "Les chaînes en direct dans cette catégorie".into();
                display.clone()
            }
            Place::Channel { login } => match &page.content {
                Content::Channel(p) => {
                    let c = &p.channel;
                    match &c.live {
                        Some(s) => {
                            live = true;
                            info = [s.title.clone(), s.game.clone(), viewers(s.viewers)].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
                        }
                        None => info = if c.followers > 0 { format!("Hors ligne · {}", followers(c.followers)) } else { "Hors ligne".into() },
                    }
                    if !p.videos.is_empty() {
                        grid_title = "Vidéos récentes".into();
                    }
                    c.name.clone()
                }
                _ => login.clone(),
            },
        };
        ui.set_heading(heading.into());
        ui.set_info(info.into());
        ui.set_live(live);
        ui.set_grid_title(grid_title.into());
        ui.set_has_avatar(matches!(page.place, Place::Channel { .. }) && matches!(page.content, Content::Channel(_)));
        self.show_avatar();
        let (busy, message, error) = match &page.content {
            Content::Loading => (true, String::new(), false),
            Content::Failed(why) => (false, why.clone(), true),
            Content::Nothing => (false, "Appuie sur OK pour écrire le nom d'une chaîne.".into(), false),
            Content::Channels(c) if c.is_empty() && page.place == Place::Search => (false, format!("Aucune chaîne trouvée pour « {} ».", self.query), false),
            Content::Streams(s) if s.is_empty() => (false, "Personne n'est en direct ici en ce moment.".into(), false),
            Content::Channel(p) if p.videos.is_empty() => (false, "Cette chaîne n'a pas de vidéos à revoir.".into(), false),
            _ => (false, String::new(), false),
        };
        ui.set_busy(busy);
        ui.set_message(message.into());
        ui.set_error(error);
        let buttons: Vec<PageButton> = self.buttons().into_iter().map(|(b, _)| b).collect();
        update_model(&self.m_buttons, buttons);
        self.show_cards();
    }

    fn show_avatar(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let (url, name) = match &self.top().content {
            Content::Channel(p) => (p.channel.avatar.clone(), p.channel.name.clone()),
            _ => (String::new(), String::new()),
        };
        let pic = (!url.is_empty()).then(|| self.pictures.get(&url, AVATAR)).flatten();
        ui.set_avatar_picture_in(pic.is_some());
        ui.set_avatar(pic.unwrap_or_default());
        ui.set_avatar_mono(mono(&name).into());
    }

    fn show_cards(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        ui.set_tall(self.tall());
        let home = self.on_home();
        let targets = self.cards();
        let cards: Vec<Card> = targets.iter().map(|t| self.card(t, home)).collect();
        update_model(&self.m_cards, cards);
        let live = matches!(targets.get(self.top().grid), Some(Target::Live(_) | Target::Channel(Channel { live: Some(_), .. })));
        ui.set_play_hint(live);
    }

    fn card(&mut self, t: &Target, home: bool) -> Card {
        let mut card = Card::default();
        let (url, size) = match t {
            Target::Channel(c) if home => {
                card.title = c.name.as_str().into();
                card.line1 = c.live.as_ref().map(|s| s.game.clone()).filter(|g| !g.is_empty()).unwrap_or_else(|| "Hors ligne".into()).into();
                card.live = c.live.is_some();
                (c.avatar.clone(), AVATAR)
            }
            Target::Add => {
                card.title = "Ajouter une chaîne".into();
                card.add = true;
                (String::new(), AVATAR)
            }
            Target::Live(s) => {
                (card.title, card.line1, card.line2, card.badge, card.live) =
                    (s.name.as_str().into(), s.title.as_str().into(), s.game.as_str().into(), viewers(s.viewers).into(), true);
                (s.thumbnail.clone(), WIDE_PICTURE)
            }
            Target::Game(g) => {
                (card.title, card.line1) = (g.display.as_str().into(), viewers(g.viewers).into());
                (g.box_art.clone(), TALL_PICTURE)
            }
            Target::Channel(c) => match &c.live {
                Some(s) => {
                    (card.title, card.line1, card.line2, card.badge, card.live) =
                        (c.name.as_str().into(), s.title.as_str().into(), s.game.as_str().into(), viewers(s.viewers).into(), true);
                    (s.thumbnail.clone(), WIDE_PICTURE)
                }
                None => {
                    (card.title, card.line1, card.line2, card.round) = (c.name.as_str().into(), "Hors ligne".into(), followers(c.followers).into(), true);
                    (c.avatar.clone(), AVATAR)
                }
            },
            Target::Video { video, .. } => {
                (card.title, card.line1, card.line2, card.badge) =
                    (video.title.as_str().into(), video.game.as_str().into(), date(&video.published).into(), length(video.seconds).into());
                (video.thumbnail.clone(), WIDE_PICTURE)
            }
            _ => (String::new(), WIDE_PICTURE),
        };
        card.mono = mono(&card.title).into();
        if let Some(p) = (!url.is_empty()).then(|| self.pictures.get(&url, size)).flatten() {
            card.picture = p;
            card.has_picture = true;
        }
        card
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

/// "2026-12-18T20:01:00Z" → "18/12/2026".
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
    fn followed_channels_live_first() {
        let live = |n: &str, v| Channel { login: n.into(), name: n.into(), live: Some(Stream { viewers: v, ..Default::default() }), ..Default::default() };
        let off = |n: &str| Channel { login: n.into(), name: n.into(), ..Default::default() };
        let mut c = vec![off("b"), live("x", 10), off("a"), live("y", 99)];
        sort_followed(&mut c);
        let names: Vec<&str> = c.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["y", "x", "a", "b"]);
    }
}
