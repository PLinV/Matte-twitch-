//! Twitch, as the app reads it: its GraphQL API (`gql.twitch.tv`), the one
//! Twitch's own web player uses, and the HLS playlists of its video
//! service (`usher.ttvnw.net`), which the system player reads itself.
//!
//! No sign-in: everything here is what anyone sees on twitch.tv without an
//! account. The channels the viewer follows are kept by the app
//! (`crate::follows`), not by Twitch.
//!
//! Every call blocks: run them off the UI thread.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use matte_http::Client;
use serde_json::{json, Value};

use crate::lang::tr;

/// The Client-ID of Twitch's own web player: the GraphQL API answers it
/// without an account (as streamlink and other players do). Should Twitch
/// change it, the one twitch.tv's page carries is read again.
const CLIENT_ID: &str = "kimne78kx3ncx6brgo4mv6wki5h1ko";
const GQL: &str = "https://gql.twitch.tv/gql";
const HOME: &str = "https://www.twitch.tv/";
const USHER: &str = "https://usher.ttvnw.net";
/// How long before asking again what failed for a moment.
const RETRY: Duration = Duration::from_millis(700);
/// The kinds of player a playback token is asked for, in turn: should
/// Twitch refuse one, the next.
const PLAYER_TYPES: [&str; 3] = ["embed", "site", "popout"];
/// The most an answer may weigh.
const LIMIT: u64 = 4 << 20;
/// How many videos a channel's page asks for.
const VIDEOS: usize = 40;
const CLIPS: usize = 20;
/// How many categories a search gives.
const FOUND_GAMES: usize = 12;
/// First parts of twitch.tv addresses that aren't channels.
const NOT_CHANNELS: [&str; 10] = ["videos", "directory", "search", "settings", "downloads", "jobs", "turbo", "p", "popout", "embed"];

/// Thumbnails are asked at this size (16:9), box art at its own.
const THUMB: (u32, u32) = (640, 360);
const BOX_ART: (u32, u32) = (285, 380);
const AVATAR: u32 = 150;
/// In the address of a video's picture while Twitch makes it.
const NO_PICTURE: &str = "/_404/";

/// Why there is no answer, or nothing to play. Shown to the viewer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No answer, or a refusal.
    Http(matte_http::Error),
    /// Twitch answered, but not what was asked: its own words.
    Answer(String),
    /// It doesn't play here, and why.
    Unplayable(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        use matte_http::Error as Http;
        match self {
            Error::Http(Http::Network(_)) => {
                f.write_str(tr("Twitch isn't answering: check the box's connection", "Twitch ne répond pas : vérifie la connexion de la box"))
            }
            Error::Http(Http::Certificate) => f.write_str(tr(
                "the connection to Twitch isn't safe: check the box's date and time",
                "la connexion à Twitch n'est pas sûre : vérifie la date et l'heure de la box",
            )),
            Error::Http(Http::Status(429)) => f.write_str(tr("Twitch asks you to wait a little", "Twitch demande d'attendre un peu")),
            Error::Http(Http::Status(s @ 500..=599)) => {
                f.write_str(&tr(format!("Twitch is having a problem right now (error {s})"), format!("Twitch a un problème en ce moment (erreur {s})")))
            }
            Error::Http(Http::Status(s)) => {
                f.write_str(&tr(format!("Twitch refuses the request (error {s})"), format!("Twitch refuse la demande (erreur {s})")))
            }
            Error::Http(Http::TooLarge) => f.write_str(tr("Twitch sent an answer that is too big", "Twitch a envoyé une réponse trop grosse")),
            Error::Answer(_) => f.write_str(tr("Twitch sent an unexpected answer", "Twitch a répondu autre chose que prévu")),
            Error::Unplayable(why) => f.write_str(why),
        }
    }
}

impl From<matte_http::Error> for Error {
    fn from(e: matte_http::Error) -> Self {
        Error::Http(e)
    }
}

/// A channel that is live.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stream {
    pub login: String,
    pub name: String,
    pub title: String,
    pub game: String,
    pub viewers: u64,
    pub thumbnail: String,
    pub avatar: String,
    /// ISO 8601, as Twitch gives it.
    pub started: String,
}

/// A category (a game, or "Just Chatting").
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Game {
    pub name: String,
    pub display: String,
    pub viewers: u64,
    pub box_art: String,
}

/// A channel, live or not.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Channel {
    pub login: String,
    pub name: String,
    pub description: String,
    pub avatar: String,
    pub followers: u64,
    /// What it streams now, if it is live.
    pub live: Option<Stream>,
    /// Followed, but Twitch doesn't know it any more: renamed, closed or
    /// banned.
    pub missing: bool,
}

/// A past broadcast, a highlight or an upload.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Video {
    pub id: String,
    pub title: String,
    pub game: String,
    pub seconds: u64,
    pub views: u64,
    /// ISO 8601, as Twitch gives it.
    pub published: String,
    pub thumbnail: String,
    /// The channel's name and picture.
    pub channel: String,
    pub avatar: String,
}

/// A moment of a live that a viewer cut out.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Clip {
    pub slug: String,
    pub title: String,
    pub game: String,
    pub seconds: u64,
    pub views: u64,
    pub created: String,
    pub thumbnail: String,
    pub channel: String,
    pub avatar: String,
}

/// The next live of a channel's schedule.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Planned {
    pub at: String,
    pub title: String,
}

/// What a channel's page shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChannelPage {
    pub channel: Channel,
    pub videos: Vec<Video>,
    /// The most watched of the last month.
    pub clips: Vec<Clip>,
    pub next: Option<Planned>,
}

/// What a search gives.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Found {
    pub channels: Vec<Channel>,
    pub games: Vec<Game>,
}

/// A sheet of a video's pictures over time, in reading order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Storyboard {
    pub sheets: Vec<String>,
    pub cols: u64,
    pub rows: u64,
    /// Of one picture.
    pub size: (u64, u64),
    pub count: u64,
    pub interval_ms: u64,
}

/// The most watched lives, and those of the most watched categories, by
/// their names.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Popular {
    pub top: Vec<Stream>,
    pub categories: Vec<(String, Vec<Stream>)>,
}

#[derive(Clone)]
pub struct Twitch {
    http: Client,
    gql: String,
    home: String,
    usher: String,
    /// The Client-ID read again from twitch.tv, once the built-in one is
    /// refused.
    client_id: Arc<Mutex<Option<String>>>,
}

impl Default for Twitch {
    fn default() -> Self {
        Twitch::at(GQL, HOME, USHER)
    }
}

/// The fields of a stream, wherever one is asked for.
fn stream_fields() -> String {
    format!(
        "id title viewersCount createdAt previewImageURL(width: {w}, height: {h}) \
         broadcaster {{ login displayName profileImageURL(width: 70) }} game {{ name displayName }}",
        w = THUMB.0,
        h = THUMB.1
    )
}

fn user_fields() -> String {
    format!(
        "login displayName description profileImageURL(width: {a}) followers {{ totalCount }} \
         stream {{ id title viewersCount createdAt previewImageURL(width: {w}, height: {h}) game {{ name displayName }} }}",
        a = AVATAR,
        w = THUMB.0,
        h = THUMB.1
    )
}

fn game_fields() -> String {
    format!("name displayName viewersCount boxArtURL(width: {w}, height: {h})", w = BOX_ART.0, h = BOX_ART.1)
}

fn video_fields() -> String {
    format!(
        "id title lengthSeconds viewCount publishedAt previewThumbnailURL(width: {w}, height: {h}) \
         game {{ name displayName }} owner {{ login displayName profileImageURL(width: 70) }}",
        w = THUMB.0,
        h = THUMB.1
    )
}

fn s(v: &Value, path: &[&str]) -> String {
    let mut v = v;
    for p in path {
        v = &v[*p];
    }
    v.as_str().unwrap_or_default().to_string()
}

fn n(v: &Value, path: &[&str]) -> u64 {
    let mut v = v;
    for p in path {
        v = &v[*p];
    }
    v.as_u64().unwrap_or_default()
}

/// A connection that must be there: without it, an answer with an error
/// in it would pass for an empty list.
fn connection<'a>(d: &'a Value, name: &str) -> Result<&'a Value, Error> {
    let v = &d[name];
    match v["edges"].is_array() {
        true => Ok(v),
        false => Err(Error::Answer(format!("no {name}"))),
    }
}

/// A text without its emojis, which Matte's fonts don't have: they would
/// leave holes in it.
fn plain(text: &str) -> String {
    let emoji = |c: char| matches!(c, '\u{1F000}'..='\u{1FAFF}' | '\u{2600}'..='\u{27BF}' | '\u{2B00}'..='\u{2BFF}' | '\u{FE00}'..='\u{FE0F}' | '\u{200D}' | '\u{20E3}' | '\u{E0000}'..='\u{E007F}');
    if !text.contains(emoji) {
        return text.trim().to_string();
    }
    text.replace(emoji, " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The nodes of a GraphQL connection (`{ edges: [{ node }] }`).
fn nodes(v: &Value) -> impl Iterator<Item = &Value> {
    v["edges"].as_array().into_iter().flatten().map(|e| &e["node"]).filter(|n| n.is_object())
}

/// A stream node (with its `broadcaster`).
pub fn parse_stream(v: &Value) -> Option<Stream> {
    let login = s(v, &["broadcaster", "login"]);
    if login.is_empty() {
        return None;
    }
    Some(Stream {
        name: or(s(v, &["broadcaster", "displayName"]), &login),
        login,
        title: plain(&s(v, &["title"])),
        game: or(s(v, &["game", "displayName"]), &s(v, &["game", "name"])),
        viewers: n(v, &["viewersCount"]),
        thumbnail: s(v, &["previewImageURL"]),
        avatar: s(v, &["broadcaster", "profileImageURL"]),
        started: s(v, &["createdAt"]),
    })
}

/// A user node (with its `stream`, if live).
pub fn parse_channel(v: &Value) -> Option<Channel> {
    let login = s(v, &["login"]);
    if login.is_empty() {
        return None;
    }
    let name = or(s(v, &["displayName"]), &login);
    let avatar = s(v, &["profileImageURL"]);
    let live = v["stream"].is_object().then(|| Stream {
        login: login.clone(),
        name: name.clone(),
        title: plain(&s(v, &["stream", "title"])),
        game: or(s(v, &["stream", "game", "displayName"]), &s(v, &["stream", "game", "name"])),
        viewers: n(v, &["stream", "viewersCount"]),
        thumbnail: s(v, &["stream", "previewImageURL"]),
        avatar: avatar.clone(),
        started: s(v, &["stream", "createdAt"]),
    });
    Some(Channel { login, name, description: plain(&s(v, &["description"])), avatar, followers: n(v, &["followers", "totalCount"]), live, missing: false })
}

pub fn parse_game(v: &Value) -> Option<Game> {
    let name = s(v, &["name"]);
    if name.is_empty() {
        return None;
    }
    Some(Game { display: or(s(v, &["displayName"]), &name), name, viewers: n(v, &["viewersCount"]), box_art: s(v, &["boxArtURL"]) })
}

pub fn parse_video(v: &Value) -> Option<Video> {
    let id = s(v, &["id"]);
    if id.is_empty() {
        return None;
    }
    Some(Video {
        id,
        title: or(plain(&s(v, &["title"])), tr("Untitled", "Sans titre")),
        game: or(s(v, &["game", "displayName"]), &s(v, &["game", "name"])),
        seconds: n(v, &["lengthSeconds"]),
        views: n(v, &["viewCount"]),
        published: s(v, &["publishedAt"]),
        thumbnail: s(v, &["previewThumbnailURL"]),
        channel: or(s(v, &["owner", "displayName"]), &s(v, &["owner", "login"])),
        avatar: s(v, &["owner", "profileImageURL"]),
    })
}

/// A clip of `channel`.
fn parse_clip(v: &Value, channel: &Channel) -> Option<Clip> {
    let slug = s(v, &["slug"]);
    if slug.is_empty() {
        return None;
    }
    Some(Clip {
        slug,
        title: or(plain(&s(v, &["title"])), tr("Untitled", "Sans titre")),
        game: or(s(v, &["game", "displayName"]), &s(v, &["game", "name"])),
        seconds: n(v, &["durationSeconds"]),
        views: n(v, &["viewCount"]),
        created: s(v, &["createdAt"]),
        thumbnail: s(v, &["thumbnailURL"]),
        channel: channel.name.clone(),
        avatar: channel.avatar.clone(),
    })
}

/// The sharpest of the storyboards at `url`, which `text` describes.
fn parse_storyboard(url: &str, text: &str) -> Option<Storyboard> {
    let base = url.rsplit_once('/')?.0;
    let all: Vec<Value> = serde_json::from_str(text).ok()?;
    let b = all.iter().max_by_key(|b| n(b, &["width"]))?;
    let names: Vec<&str> = b["images"].as_array()?.iter().filter_map(Value::as_str).collect();
    let board = Storyboard {
        sheets: names.iter().map(|i| format!("{base}/{i}")).collect(),
        cols: n(b, &["cols"]),
        rows: n(b, &["rows"]),
        size: (n(b, &["width"]), n(b, &["height"])),
        count: n(b, &["count"]),
        interval_ms: (b["interval"].as_f64()? * 1000.0) as u64,
    };
    let usable = board.cols * board.rows * board.interval_ms * board.size.0 * board.size.1 > 0 && !names.iter().any(|n| n.contains('/'));
    usable.then_some(board)
}

/// A thumbnail at the size of a full-screen backdrop: Twitch's preview
/// and video pictures carry their size in their address.
pub fn large(url: &str) -> String {
    url.replace("640x360", "1280x720").replace(&format!("{}x{}", BOX_ART.0, BOX_ART.1), "570x760")
}

fn or(a: String, b: &str) -> String {
    if a.is_empty() {
        b.to_string()
    } else {
        a
    }
}

/// Percent-encoding of a query parameter's value.
pub fn encode(v: &str) -> String {
    let mut out = String::with_capacity(v.len() * 3);
    for b in v.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// What follows `twitch.tv/` in an address, if it is one.
fn address(typed: &str) -> Option<&str> {
    let (host, path) = typed.split_once("twitch.tv/")?;
    let host = host.trim_start_matches("https://").trim_start_matches("http://");
    (host.is_empty() || host.ends_with('.')).then_some(path)
}

/// A login as Twitch accepts it: letters, digits and `_`, lower case.
/// Also the channel of a twitch.tv address, whatever page of the channel
/// it is.
pub fn as_login(typed: &str) -> Option<String> {
    let typed = typed.trim().to_lowercase();
    let path = address(&typed);
    let l = path.unwrap_or(&typed).split(['?', '#']).next().unwrap_or_default();
    let l = match path {
        Some(_) => l.split('/').next().unwrap_or_default(),
        None => l.trim_end_matches('/').trim_start_matches('@'),
    };
    let known = !l.is_empty() && l.len() <= 25 && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    (known && !(path.is_some() && NOT_CHANNELS.contains(&l))).then(|| l.to_string())
}

/// The video of a twitch.tv address (`/videos/123`), or of the app's own
/// links (`video/123`).
pub fn as_video(typed: &str) -> Option<String> {
    let typed = typed.trim();
    let id = address(typed).and_then(|p| p.strip_prefix("videos/")).or_else(|| typed.strip_prefix("video/"))?;
    let id = id.split(['?', '#', '/']).next().unwrap_or_default();
    is_video(id).then(|| id.to_string())
}

fn is_video(id: &str) -> bool {
    !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit())
}

/// The language of the lives the viewer wants to see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language {
    /// Twitch's code; none for all of them.
    code: Option<&'static str>,
    english: &'static str,
    french: &'static str,
}

impl Language {
    pub const ALL: [Language; 8] = [
        Language { code: None, english: "All", french: "Toutes" },
        Language { code: Some("FR"), english: "French", french: "Français" },
        Language { code: Some("EN"), english: "English", french: "Anglais" },
        Language { code: Some("ES"), english: "Spanish", french: "Espagnol" },
        Language { code: Some("DE"), english: "German", french: "Allemand" },
        Language { code: Some("IT"), english: "Italian", french: "Italien" },
        Language { code: Some("PT"), english: "Portuguese", french: "Portugais" },
        Language { code: Some("JA"), english: "Japanese", french: "Japonais" },
    ];

    pub fn label(self) -> &'static str {
        tr(self.english, self.french)
    }

    /// What is kept of the choice for the next runs, whatever the box's
    /// language: the French name, as version 0.1.0 wrote it.
    pub fn kept(self) -> &'static str {
        self.french
    }

    pub fn from_kept(s: &str) -> Option<Language> {
        Self::ALL.into_iter().find(|l| l.kept() == s.trim())
    }

    /// As Twitch's queries take it: a list, or null.
    fn asked(self) -> Value {
        self.code.map(|c| json!([c])).unwrap_or_default()
    }
}

impl Default for Language {
    fn default() -> Self {
        Self::ALL[0]
    }
}

/// The most a picture may be tall, by the viewer's choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Quality {
    /// The master playlist: the player starts at the best and comes down
    /// when the network can't keep up.
    #[default]
    Auto,
    /// The best there is, and only it.
    Source,
    P1080,
    P720,
    P480,
    P360,
    P160,
}

impl Quality {
    pub const ALL: [Quality; 7] = [Quality::Auto, Quality::Source, Quality::P1080, Quality::P720, Quality::P480, Quality::P360, Quality::P160];

    pub fn label(self) -> &'static str {
        match self {
            Quality::Auto => "Auto",
            Quality::Source => "Source",
            Quality::P1080 => "1080p",
            Quality::P720 => "720p",
            Quality::P480 => "480p",
            Quality::P360 => "360p",
            Quality::P160 => "160p",
        }
    }

    /// None for Auto: the master playlist.
    pub fn max_height(self) -> Option<u32> {
        match self {
            Quality::Auto => None,
            Quality::Source => Some(u32::MAX),
            Quality::P1080 => Some(1080),
            Quality::P720 => Some(720),
            Quality::P480 => Some(480),
            Quality::P360 => Some(360),
            Quality::P160 => Some(160),
        }
    }

    pub fn from_label(s: &str) -> Option<Quality> {
        Self::ALL.into_iter().find(|q| q.label() == s.trim())
    }
}

/// A rendition with pictures in a master playlist.
#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    pub url: String,
    pub bandwidth: u64,
    /// Of the picture's shorter side: 1080 for 1080p, upright or not.
    pub height: u32,
}

/// The renditions with pictures of a master playlist (`audio_only` has
/// none), with their absolute addresses as Twitch gives them.
pub fn variants(master: &str) -> Vec<Variant> {
    let mut out = Vec::new();
    let mut pending: Option<(u64, u32)> = None;
    for line in master.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(attrs) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let get = |key: &str| attrs.split(',').find_map(|a| a.strip_prefix(key)?.strip_prefix('='));
            let bandwidth = get("BANDWIDTH").and_then(|b| b.parse().ok()).unwrap_or(0);
            let height = get("RESOLUTION").and_then(|r| r.split_once('x')).and_then(|(w, h)| Some(w.parse::<u32>().ok()?.min(h.parse().ok()?)));
            pending = height.map(|h| (bandwidth, h));
        } else if !line.starts_with('#') {
            if let Some((bandwidth, height)) = pending.take() {
                if line.starts_with("https://") {
                    out.push(Variant { url: line.to_string(), bandwidth, height });
                }
            }
        }
    }
    out
}

/// The rendition to play for `quality`: the richest at most as tall,
/// else the smallest there is.
pub fn choose(variants: &[Variant], quality: Quality) -> Option<&Variant> {
    let max = quality.max_height()?;
    variants.iter().filter(|v| v.height <= max).max_by_key(|v| (v.height, v.bandwidth)).or_else(|| variants.iter().min_by_key(|v| (v.height, v.bandwidth)))
}

/// What a playback token says against playing: forbidden (with Twitch's
/// reason), or some renditions kept for the channel's subscribers.
fn restrictions(token: &str) -> (Option<String>, bool) {
    let v: Value = serde_json::from_str(token).unwrap_or_default();
    let forbidden = v["authorization"]["forbidden"].as_bool().unwrap_or(false).then(|| s(&v, &["authorization", "reason"]));
    let for_subscribers = v["chansub"]["restricted_bitrates"].as_array().is_some_and(|r| !r.is_empty());
    (forbidden, for_subscribers)
}

/// The error for a token Twitch says can't play.
fn forbidden(reason: String) -> Error {
    Error::Unplayable(match reason.is_empty() {
        true => tr("Twitch doesn't show it here", "Twitch ne le montre pas ici").into(),
        false => format!("{} ({reason})", tr("Twitch doesn't show it here", "Twitch ne le montre pas ici")),
    })
}

/// What may go by itself if asked again a moment later.
fn transient(e: &matte_http::Error) -> bool {
    matches!(e, matte_http::Error::Network(_) | matte_http::Error::Status(429 | 500..=599))
}

/// What the GraphQL API answers a Client-ID it doesn't take.
fn refused(e: &matte_http::Error) -> bool {
    matches!(e, matte_http::Error::Status(400 | 401 | 403 | 410))
}

/// The Client-ID in twitch.tv's page: `clientId="..."`.
fn client_id_in(page: &str) -> Option<String> {
    let rest = &page[page.find("clientId=\"")? + "clientId=\"".len()..];
    let id = &rest[..rest.find('"')?];
    (!id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric())).then(|| id.to_string())
}

impl Twitch {
    /// A Twitch whose GraphQL API, page and playlists are at these
    /// addresses.
    fn at(gql: &str, home: &str, usher: &str) -> Self {
        Twitch { http: Client::default(), gql: gql.into(), home: home.into(), usher: usher.into(), client_id: Arc::default() }
    }

    fn client_id(&self) -> String {
        self.client_id.lock().unwrap().clone().unwrap_or_else(|| CLIENT_ID.into())
    }

    /// The Client-ID twitch.tv's page carries now, if it isn't the one
    /// refused.
    fn read_client_id(&self, refused: &str) -> Option<String> {
        let page = match self.http.get(&self.home, &Vec::new(), LIMIT) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) => {
                log::warn!("twitch: the page, for its Client-ID: {e}");
                return None;
            }
        };
        let id = client_id_in(&page).filter(|id| id != refused)?;
        log::info!("twitch: the Client-ID was refused; twitch.tv now uses another, taken");
        *self.client_id.lock().unwrap() = Some(id.clone());
        Some(id)
    }

    /// A body posted to the GraphQL API: asked again once what failed for
    /// a moment, and with twitch.tv's Client-ID of now if the one used is
    /// refused.
    fn post(&self, body: &str) -> Result<Vec<u8>, matte_http::Error> {
        let once = |id: &str| {
            let headers = vec![("Client-ID".to_string(), id.to_string())];
            match self.http.post(&self.gql, &headers, body, LIMIT) {
                Err(e) if transient(&e) => {
                    log::warn!("twitch: {e}; asked again");
                    std::thread::sleep(RETRY);
                    self.http.post(&self.gql, &headers, body, LIMIT)
                }
                r => r,
            }
        };
        let id = self.client_id();
        match once(&id) {
            Err(e) if refused(&e) => match self.read_client_id(&id) {
                Some(new) => once(&new),
                None => Err(e),
            },
            r => r,
        }
    }

    /// One GraphQL query; its `data`, or the first error if there is none.
    fn query(&self, query: &str, variables: Value) -> Result<Value, Error> {
        let body = json!({ "query": query, "variables": variables }).to_string();
        let bytes = self.post(&body)?;
        let v: Value = serde_json::from_slice(&bytes).map_err(|e| Error::Answer(e.to_string()))?;
        if let Some(e) = v["errors"].as_array().and_then(|e| e.first()) {
            if v["data"].is_null() {
                return Err(Error::Answer(s(e, &["message"])));
            }
            log::warn!("twitch: partial answer: {}", s(e, &["message"]));
        }
        Ok(v["data"].clone())
    }

    /// The live channels with the most viewers, and those of the
    /// `categories` most watched categories. One request: one for each category takes seconds.
    pub fn popular(&self, language: Language, first: usize, categories: usize, each: usize) -> Result<Popular, Error> {
        let q = format!(
            "query($languages: [Language!], $first: Int!, $categories: Int!, $each: Int!) {{ \
             streams(first: $first, options: {{ sort: VIEWER_COUNT, broadcasterLanguages: $languages }}) {{ edges {{ node {{ {f} }} }} }} \
             games(first: $categories, options: {{ sort: VIEWER_COUNT }}) {{ edges {{ node {{ name displayName \
             streams(first: $each, options: {{ sort: VIEWER_COUNT, broadcasterLanguages: $languages }}) {{ edges {{ node {{ {f} }} }} }} }} }} }} }}",
            f = stream_fields()
        );
        let d = self.query(&q, json!({ "languages": language.asked(), "first": first, "categories": categories, "each": each }))?;
        let top = nodes(connection(&d, "streams")?).filter_map(parse_stream).collect();
        let games = nodes(&d["games"]).filter_map(|g| Some((parse_game(g)?.display, nodes(&g["streams"]).filter_map(parse_stream).collect()))).collect();
        Ok(Popular { top, categories: games })
    }

    /// The categories with the most viewers.
    pub fn top_games(&self, first: usize) -> Result<Vec<Game>, Error> {
        let q = format!("query($first: Int!) {{ games(first: $first, options: {{ sort: VIEWER_COUNT }}) {{ edges {{ node {{ {} }} }} }} }}", game_fields());
        let d = self.query(&q, json!({ "first": first }))?;
        Ok(nodes(connection(&d, "games")?).filter_map(parse_game).collect())
    }

    /// A category's live channels, the most watched first.
    pub fn game_streams(&self, name: &str, language: Language, first: usize) -> Result<Vec<Stream>, Error> {
        let q = format!(
            "query($name: String!, $languages: [Language!], $first: Int!) {{ game(name: $name) {{ \
             streams(first: $first, options: {{ sort: VIEWER_COUNT, broadcasterLanguages: $languages }}) {{ edges {{ node {{ {} }} }} }} }} }}",
            stream_fields()
        );
        let d = self.query(&q, json!({ "name": name, "languages": language.asked(), "first": first }))?;
        Ok(nodes(&d["game"]["streams"]).filter_map(parse_stream).collect())
    }

    /// Channels by their logins, in that order (the ones Twitch knows).
    pub fn channels(&self, logins: &[String]) -> Result<Vec<Channel>, Error> {
        if logins.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        // Twitch takes at most 100 logins a query.
        for chunk in logins.chunks(100) {
            let q = format!("query($logins: [String!]) {{ users(logins: $logins) {{ {} }} }}", user_fields());
            let d = self.query(&q, json!({ "logins": chunk }))?;
            let users = d["users"].as_array().ok_or_else(|| Error::Answer("no users".into()))?;
            out.extend(users.iter().filter_map(parse_channel));
        }
        Ok(out)
    }

    /// Channels and categories whose name matches `text`; the channel with
    /// exactly that login first, if there is one.
    pub fn search(&self, text: &str) -> Result<Found, Error> {
        let login = as_login(text);
        // Twitch finds nothing for an address.
        let text = login.as_deref().filter(|_| text.contains('/')).unwrap_or(text);
        let q = format!(
            "query($q: String!, $first: Int!, $games: Int!) {{ searchUsers(userQuery: $q, first: $first) {{ edges {{ node {{ {} }} }} }} \
             searchCategories(query: $q, first: $games) {{ edges {{ node {{ {} }} }} }} }}",
            user_fields(),
            game_fields()
        );
        let found = self.query(&q, json!({ "q": text, "first": 30, "games": FOUND_GAMES }));
        let games: Vec<Game> = found.iter().flat_map(|d| nodes(&d["searchCategories"])).filter_map(parse_game).collect();
        let found = found.and_then(|d| Ok(connection(&d, "searchUsers")?.clone()));
        let mut channels: Vec<Channel> = match &found {
            Ok(d) => nodes(d).filter_map(parse_channel).collect(),
            Err(e) => {
                log::warn!("twitch: search: {e}");
                Vec::new()
            }
        };
        if let Some(login) = login {
            if !channels.iter().any(|c| c.login == login) {
                if let Ok(mut exact) = self.channels(&[login]) {
                    channels.splice(0..0, exact.drain(..));
                }
            }
        }
        match found {
            Err(e) if channels.is_empty() && games.is_empty() => Err(e),
            _ => Ok(Found { channels, games }),
        }
    }

    /// A channel, its latest past broadcasts, its clips and its next live.
    pub fn channel_page(&self, login: &str) -> Result<Option<ChannelPage>, Error> {
        let q = format!(
            "query($login: String!, $first: Int!, $clips: Int!) {{ user(login: $login) {{ {} \
             videos(first: $first, sort: TIME) {{ edges {{ node {{ {} }} }} }} \
             clips(first: $clips, criteria: {{ period: LAST_MONTH, sort: VIEWS_DESC }}) {{ edges {{ node {{ \
             slug title viewCount durationSeconds createdAt thumbnailURL(width: 480, height: 272) game {{ name displayName }} }} }} }} \
             channel {{ schedule {{ nextSegment {{ startAt title }} }} }} }} }}",
            user_fields(),
            video_fields()
        );
        let d = self.query(&q, json!({ "login": login, "first": VIDEOS, "clips": CLIPS }))?;
        let user = &d["user"];
        let Some(channel) = parse_channel(user) else { return Ok(None) };
        let mut videos: Vec<Video> = nodes(&user["videos"]).filter_map(parse_video).collect();
        // The video of a live still going has no picture yet: the live's.
        for v in videos.iter_mut().filter(|v| v.thumbnail.contains(NO_PICTURE)) {
            v.thumbnail = channel.live.as_ref().map(|s| s.thumbnail.clone()).unwrap_or_default();
        }
        let clips = nodes(&user["clips"]).filter_map(|c| parse_clip(c, &channel)).collect();
        let segment = &user["channel"]["schedule"]["nextSegment"];
        let next = segment.is_object().then(|| Planned { at: s(segment, &["startAt"]), title: plain(&s(segment, &["title"])) });
        Ok(Some(ChannelPage { channel, videos, clips, next }))
    }

    /// Videos by their ids, in that order (the ones still on Twitch).
    pub fn videos(&self, ids: &[String]) -> Result<Vec<Video>, Error> {
        // Twitch has no list of videos by id: one field for each.
        let fields: String = ids.iter().filter(|id| is_video(id)).map(|id| format!("v{id}: video(id: \"{id}\") {{ {} }} ", video_fields())).collect();
        if fields.is_empty() {
            return Ok(Vec::new());
        }
        let d = self.query(&format!("query {{ {fields} }}"), json!({}))?;
        Ok(ids
            .iter()
            .filter_map(|id| parse_video(&d[format!("v{id}")]))
            .map(|v| if v.thumbnail.contains(NO_PICTURE) { Video { thumbnail: String::new(), ..v } } else { v })
            .collect())
    }

    /// The games of a video, each with when it starts (ms), and the
    /// address of what describes its storyboards.
    pub fn moments(&self, id: &str) -> Result<(Vec<(String, i64)>, String), Error> {
        let q = "query($id: ID!) { video(id: $id) { seekPreviewsURL moments(first: 100, momentRequestType: VIDEO_CHAPTER_MARKERS) { \
                 edges { node { description positionMilliseconds } } } } }";
        let d = self.query(q, json!({ "id": id }))?;
        let v = &d["video"];
        let games = nodes(&v["moments"]).map(|m| (plain(&s(m, &["description"])), n(m, &["positionMilliseconds"]) as i64)).collect();
        Ok((games, s(v, &["seekPreviewsURL"])))
    }

    /// A video's pictures over time, from the address `moments` gives.
    pub fn storyboard(&self, url: &str) -> Option<Storyboard> {
        parse_storyboard(url, &self.playlist(url).ok()?)
    }

    /// A picture as it is at `url`, `most` bytes at most.
    pub fn picture(&self, url: &str, most: u64) -> Option<Vec<u8>> {
        self.http.get(url, &Vec::new(), most).ok()
    }

    /// The file of a clip. It has a single quality once chosen: in Auto,
    /// one that a slow network follows too.
    pub fn clip_url(&self, slug: &str, quality: Quality) -> Result<String, Error> {
        let q = "query($slug: ID!, $playerType: String!) { clip(slug: $slug) { videoQualities { frameRate quality sourceURL } \
                 playbackAccessToken(params: { platform: \"web\", playerBackend: \"mediaplayer\", playerType: $playerType }) { value signature } } }";
        let d = self.query(q, json!({ "slug": slug, "playerType": PLAYER_TYPES[0] }))?;
        let clip = &d["clip"];
        if clip.is_null() {
            return Err(Error::Unplayable(tr("it is no longer on Twitch", "il n'est plus sur Twitch").into()));
        }
        let files: Vec<Variant> = clip["videoQualities"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| {
                Some(Variant {
                    url: s(f, &["sourceURL"]),
                    bandwidth: f["frameRate"].as_f64().unwrap_or_default() as u64,
                    height: f["quality"].as_str()?.parse().ok()?,
                })
            })
            .filter(|v| v.url.starts_with("https://"))
            .collect();
        let quality = if quality == Quality::Auto { Quality::P720 } else { quality };
        let (value, sig) = (s(clip, &["playbackAccessToken", "value"]), s(clip, &["playbackAccessToken", "signature"]));
        let file = choose(&files, quality).filter(|_| !value.is_empty()).ok_or_else(|| Error::Answer("no file for the clip".into()))?;
        log::info!("twitch: playing a clip in {}p", file.height);
        Ok(format!("{}?sig={}&token={}", file.url, encode(&sig), encode(&value)))
    }

    /// The playback token Twitch's web player gets for a live channel or
    /// a video: `(value, signature)`, for the first kind of player Twitch
    /// gives one.
    fn token(&self, login: Option<&str>, video: Option<&str>) -> Result<(String, String), Error> {
        let mut failed = None;
        for player in PLAYER_TYPES {
            match self.token_for(login, video, player) {
                Ok(t) => return Ok(t),
                Err(e) => {
                    log::warn!("twitch: no playback token for the {player} player: {e}");
                    failed = Some(e);
                }
            }
        }
        Err(failed.unwrap_or_else(|| Error::Answer("no playback token".into())))
    }

    fn token_for(&self, login: Option<&str>, video: Option<&str>, player: &str) -> Result<(String, String), Error> {
        let q = "query($login: String!, $isLive: Boolean!, $vodID: ID!, $isVod: Boolean!, $playerType: String!) { \
                 streamPlaybackAccessToken(channelName: $login, params: { platform: \"web\", playerBackend: \"mediaplayer\", playerType: $playerType }) @include(if: $isLive) { value signature } \
                 videoPlaybackAccessToken(id: $vodID, params: { platform: \"web\", playerBackend: \"mediaplayer\", playerType: $playerType }) @include(if: $isVod) { value signature } }";
        let d = self.query(
            q,
            json!({
                "login": login.unwrap_or_default(),
                "isLive": login.is_some(),
                "vodID": video.unwrap_or_default(),
                "isVod": video.is_some(),
                "playerType": player,
            }),
        )?;
        let t = if login.is_some() { &d["streamPlaybackAccessToken"] } else { &d["videoPlaybackAccessToken"] };
        let (value, sig) = (s(t, &["value"]), s(t, &["signature"]));
        if value.is_empty() || sig.is_empty() {
            return Err(Error::Answer("no playback token".into()));
        }
        Ok((value, sig))
    }

    /// The HLS playlist of a live channel, for the system player. The
    /// token is short-lived and public (what twitch.tv shows anyone), and
    /// Twitch takes it only in the URL.
    pub fn live_url(&self, login: &str, quality: Quality) -> Result<String, Error> {
        let (token, sig) = self.token(Some(login), None)?;
        if let (Some(reason), _) = restrictions(&token) {
            return Err(forbidden(reason));
        }
        let master = format!(
            "{}/api/channel/hls/{login}.m3u8?{}",
            self.usher,
            usher_params(
                ("token", &token),
                ("sig", &sig),
                &[("fast_bread", "true"), ("player_backend", "mediaplayer"), ("playlist_include_framerate", "true")]
            )
        );
        let text = match self.playlist(&master) {
            // What usher says of a channel that isn't live.
            Err(matte_http::Error::Status(404)) => return Err(Error::Unplayable(tr("this stream has ended", "ce live est terminé").into())),
            r => r,
        };
        Ok(rendition(master, text, quality))
    }

    /// The HLS playlist of a past broadcast.
    pub fn video_url(&self, id: &str, quality: Quality) -> Result<String, Error> {
        let (token, sig) = self.token(None, Some(id))?;
        let (forbidden_for, for_subscribers) = restrictions(&token);
        if let Some(reason) = forbidden_for {
            return Err(forbidden(reason));
        }
        let master = format!("{}/vod/{id}.m3u8?{}", self.usher, usher_params(("nauth", &token), ("nauthsig", &sig), &[("player_backend", "mediaplayer")]));
        // Kept for subscribers, some renditions or all of them: all, if
        // Twitch doesn't give the playlist.
        let text = match self.playlist(&master) {
            Err(matte_http::Error::Status(403)) if for_subscribers => {
                return Err(Error::Unplayable(tr("it is for the channel's subscribers only", "elle est réservée aux abonnés de la chaîne").into()))
            }
            Err(matte_http::Error::Status(404)) => return Err(Error::Unplayable(tr("it is no longer on Twitch", "elle n'est plus sur Twitch").into())),
            r => r,
        };
        Ok(rendition(master, text, quality))
    }

    /// A playlist, asked again once if it failed for a moment.
    fn playlist(&self, url: &str) -> Result<String, matte_http::Error> {
        let got = match self.http.get(url, &Vec::new(), LIMIT) {
            Err(e) if transient(&e) => {
                std::thread::sleep(RETRY);
                self.http.get(url, &Vec::new(), LIMIT)
            }
            r => r,
        };
        got.map(|b| String::from_utf8_lossy(&b).into_owned())
    }
}

/// In Auto, the master playlist, for the player to move between its
/// renditions; else the playlist of the one asked for. The master
/// playlist if its text didn't come, so that it plays anyway.
fn rendition(master: String, text: Result<String, matte_http::Error>, quality: Quality) -> String {
    let text = text.unwrap_or_else(|e| {
        log::warn!("twitch: the renditions: {e}");
        String::new()
    });
    match choose(&variants(&text), quality) {
        Some(v) => {
            log::info!("twitch: playing {}p at {} b/s", v.height, v.bandwidth);
            v.url.clone()
        }
        None => master,
    }
}

/// The query of a usher.ttvnw.net playlist: the token and its signature
/// under the names a live (`token`, `sig`) or a video (`nauth`,
/// `nauthsig`) takes.
fn usher_params(token: (&str, &str), sig: (&str, &str), extra: &[(&str, &str)]) -> String {
    let p_value = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(1) % 9_999_999).to_string();
    let mut p: Vec<(&str, &str)> = vec![
        ("allow_source", "true"),
        ("allow_audio_only", "true"),
        // H.264: what every box decodes.
        ("supported_codecs", "avc1"),
        ("p", &p_value),
        sig,
        token,
    ];
    p.extend_from_slice(extra);
    p.iter().map(|(k, v)| format!("{k}={}", encode(v))).collect::<Vec<_>>().join("&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_are_read_from_their_nodes() {
        let v = json!({ "edges": [
            { "node": { "title": "Speedrun", "viewersCount": 1234, "previewImageURL": "https://x/p.jpg",
                        "broadcaster": { "login": "zerator", "displayName": "ZeratoR", "profileImageURL": "https://x/a.png" },
                        "game": { "name": "Minecraft", "displayName": "Minecraft" } } },
            { "node": { "title": "no broadcaster" } }
        ]});
        let s: Vec<Stream> = nodes(&v).filter_map(parse_stream).collect();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].login, "zerator");
        assert_eq!(s[0].name, "ZeratoR");
        assert_eq!(s[0].viewers, 1234);
        assert_eq!(s[0].game, "Minecraft");
    }

    #[test]
    fn a_channel_is_live_only_with_a_stream() {
        let off = parse_channel(&json!({ "login": "a", "displayName": "A", "stream": null })).unwrap();
        assert!(off.live.is_none());
        let on = parse_channel(&json!({ "login": "a", "stream": { "title": "t", "viewersCount": 3 } })).unwrap();
        assert_eq!(on.name, "a");
        assert_eq!(on.live.unwrap().viewers, 3);
    }

    #[test]
    fn backdrops_are_asked_larger() {
        assert_eq!(large("https://x/live_user_a-640x360.jpg"), "https://x/live_user_a-1280x720.jpg");
        assert_eq!(large("https://x/art/509658-285x380.jpg"), "https://x/art/509658-570x760.jpg");
    }

    #[test]
    fn logins_are_cleaned_up() {
        assert_eq!(as_login(" @ZeratoR "), Some("zerator".into()));
        assert_eq!(as_login("https://www.twitch.tv/squeezie"), Some("squeezie".into()));
        assert_eq!(as_login("https://www.twitch.tv/squeezie/"), Some("squeezie".into()));
        assert_eq!(as_login("twitch.tv/zerator?ref=x"), Some("zerator".into()));
        assert_eq!(as_login("https://www.twitch.tv/squeezie/videos?filter=all"), Some("squeezie".into()));
        assert_eq!(as_login("https://m.twitch.tv/squeezie"), Some("squeezie".into()));
        assert_eq!(as_login("https://www.twitch.tv/videos/2967033037"), None, "a video, not a channel");
        assert_eq!(as_login("https://www.twitch.tv/directory/category/chess"), None);
        assert_eq!(as_login("videos"), Some("videos".into()), "typed, it is a name");
        assert_eq!(as_login("https://nottwitch.tv/squeezie"), None);
        assert_eq!(as_login("two words"), None);
        assert_eq!(as_login(""), None);
    }

    #[test]
    fn tokens_are_encoded_in_the_url() {
        let p = usher_params(("token", "{\"a\":1}"), ("sig", "abc"), &[]);
        assert!(p.contains("token=%7B%22a%22%3A1%7D"));
        assert!(p.contains("&sig=abc"));
        assert!(p.contains("supported_codecs=avc1"));
        let v = usher_params(("nauth", "t"), ("nauthsig", "s"), &[]);
        assert!(v.contains("&nauth=t") && v.contains("&nauthsig=s") && !v.contains("&token=") && !v.contains("&sig="));
    }

    const MASTER: &str = "#EXTM3U\n\
        #EXT-X-MEDIA:TYPE=VIDEO,GROUP-ID=\"chunked\",NAME=\"1080p60 (source)\",AUTOSELECT=YES,DEFAULT=YES\n\
        #EXT-X-STREAM-INF:BANDWIDTH=8396816,RESOLUTION=1920x1080,CODECS=\"avc1.64002A,mp4a.40.2\",VIDEO=\"chunked\",FRAME-RATE=60.000\n\
        https://x/source.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=4198081,RESOLUTION=1280x720,CODECS=\"avc1.640020,mp4a.40.2\",VIDEO=\"720p60\",FRAME-RATE=60.000\n\
        https://x/720p60.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2373000,RESOLUTION=1280x720,CODECS=\"avc1.4D401F,mp4a.40.2\",VIDEO=\"720p30\",FRAME-RATE=30.000\n\
        https://x/720p30.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1517750,RESOLUTION=852x480,CODECS=\"avc1.64001F,mp4a.40.2\",VIDEO=\"480p30\",FRAME-RATE=30.000\n\
        https://x/480p30.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=216591,CODECS=\"mp4a.40.2\",VIDEO=\"audio_only\"\n\
        https://x/audio_only.m3u8\n";

    #[test]
    fn renditions_are_read_without_the_sound_only_one() {
        let v = variants(MASTER);
        assert_eq!(v.len(), 4);
        assert_eq!(v[0], Variant { url: "https://x/source.m3u8".into(), bandwidth: 8396816, height: 1080 });
        assert!(v.iter().all(|v| !v.url.contains("audio_only")));
    }

    #[test]
    fn the_rendition_fits_the_quality() {
        let v = variants(MASTER);
        assert_eq!(choose(&v, Quality::Auto), None);
        assert_eq!(choose(&v, Quality::P720).unwrap().url, "https://x/720p60.m3u8");
        assert_eq!(choose(&v, Quality::P480).unwrap().url, "https://x/480p30.m3u8");
        let only_big = variants("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1,RESOLUTION=1920x1080\nhttps://x/a.m3u8\n");
        assert_eq!(choose(&only_big, Quality::P480).unwrap().url, "https://x/a.m3u8");
        assert_eq!(Quality::from_label(Quality::P720.label()), Some(Quality::P720));
        assert_eq!(choose(&v, Quality::Source).unwrap().url, "https://x/source.m3u8");
        assert_eq!(choose(&v, Quality::P1080).unwrap().url, "https://x/source.m3u8");
        assert_eq!(choose(&v, Quality::P360).unwrap().url, "https://x/480p30.m3u8", "the smallest there is");
        let upright = variants("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1,RESOLUTION=1080x1920\nhttps://x/a.m3u8\n");
        assert_eq!(upright[0].height, 1080, "upright, 1080p too");
        for q in Quality::ALL {
            assert_eq!(Quality::from_label(&format!("{}\n", q.label())), Some(q));
        }
    }

    #[test]
    fn what_a_token_says_against_playing() {
        let open = r#"{"authorization":{"forbidden":false,"reason":""},"chansub":{"restricted_bitrates":[]}}"#;
        assert_eq!(restrictions(open), (None, false));
        let subs = r#"{"authorization":{"forbidden":false,"reason":""},"chansub":{"restricted_bitrates":["chunked","720p60"]}}"#;
        assert_eq!(restrictions(subs), (None, true));
        let geo = r#"{"authorization":{"forbidden":true,"reason":"geoblocked"},"chansub":{"restricted_bitrates":[]}}"#;
        assert_eq!(restrictions(geo), (Some("geoblocked".into()), false));
        assert_eq!(restrictions("not json"), (None, false));
    }

    #[test]
    fn the_client_id_is_read_from_the_page() {
        assert_eq!(client_id_in("<script>window.__twilightBuildID=\"x\";clientId=\"abc123\",x</script>"), Some("abc123".into()));
        assert_eq!(client_id_in("clientId=\"\""), None);
        assert_eq!(client_id_in("clientId=\"a b\""), None);
        assert_eq!(client_id_in("nothing"), None);
    }

    /// A server answering each request with what `answer` makes of its
    /// path, its Client-ID and its body; what it was asked, in order.
    fn serve(answer: impl Fn(&str, &str, &str) -> (u16, String) + Send + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(mut conn) = conn else { continue };
                let mut r = BufReader::new(conn.try_clone().unwrap());
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let path = line.split(' ').nth(1).unwrap_or_default().to_string();
                let (mut id, mut len) = (String::new(), 0usize);
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    let (k, v) = h.split_once(':').unwrap_or_default();
                    match k.to_ascii_lowercase().as_str() {
                        "client-id" => id = v.trim().to_string(),
                        "content-length" => len = v.trim().parse().unwrap_or(0),
                        _ => {}
                    }
                }
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                log.lock().unwrap().push(format!("{path} {id}"));
                let (status, text) = answer(&path, &id, &String::from_utf8_lossy(&body));
                let _ = write!(conn, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
            }
        });
        (base, asked)
    }

    fn at(base: &str) -> Twitch {
        Twitch::at(&format!("{base}/gql"), &format!("{base}/"), &format!("{base}/usher"))
    }

    fn top(t: &Twitch) -> Result<Vec<Stream>, Error> {
        t.popular(Language::default(), 1, 0, 0).map(|p| p.top)
    }

    const TOP: &str = r#"{"data":{"streams":{"edges":[{"node":{"id":"1","title":"t","viewersCount":3,"broadcaster":{"login":"a","displayName":"A"}}}]}}}"#;

    #[test]
    fn a_refused_client_id_is_replaced_by_the_one_twitch_tv_uses_now() {
        let (base, asked) = serve(|path, id, _| match (path, id) {
            ("/", _) => (200, "<html>clientId=\"newone\"</html>".into()),
            (_, "newone") => (200, TOP.into()),
            _ => (400, r#"{"error":"Bad Request"}"#.into()),
        });
        let t = at(&base);
        assert_eq!(top(&t).unwrap()[0].login, "a");
        assert_eq!(top(&t).unwrap()[0].login, "a");
        assert_eq!(*asked.lock().unwrap(), [format!("/gql {CLIENT_ID}"), "/ ".into(), "/gql newone".into(), "/gql newone".into()], "the page read once");
    }

    #[test]
    fn what_fails_for_a_moment_is_asked_again_once() {
        let (base, asked) = serve(|_, _, _| (503, String::new()));
        let t = at(&base);
        assert_eq!(top(&t).map(|_| ()), Err(Error::Http(matte_http::Error::Status(503))));
        assert_eq!(asked.lock().unwrap().len(), 2);
        let n = Arc::new(Mutex::new(0));
        let (base, _) = serve(move |_, _, _| {
            let mut n = n.lock().unwrap();
            *n += 1;
            if *n == 1 {
                (502, String::new())
            } else {
                (200, TOP.into())
            }
        });
        let t = at(&base);
        assert_eq!(top(&t).unwrap().len(), 1);
    }

    #[test]
    fn a_playback_token_refused_for_one_player_is_asked_for_the_next() {
        let (base, asked) = serve(|path, _, body| match body.contains(r#""playerType":"site""#) {
            _ if path.starts_with("/usher") => (200, MASTER.into()),
            true => (200, TOKEN.into()),
            false => (200, r#"{"data":null,"errors":[{"message":"no"}]}"#.into()),
        });
        let t = at(&base);
        let url = t.live_url("a", Quality::Auto).unwrap();
        assert!(url.contains("token=v") && url.contains("sig=s"), "{url}");
        assert_eq!(asked.lock().unwrap().iter().filter(|a| a.starts_with("/gql")).count(), 2, "embed, then site");
        assert_eq!(t.live_url("a", Quality::P720).unwrap(), "https://x/720p60.m3u8");
    }

    const TOKEN: &str = r#"{"data":{"streamPlaybackAccessToken":{"value":"v","signature":"s"}}}"#;

    #[test]
    fn a_live_that_ended_says_so_and_a_playlist_that_fails_is_left_to_the_player() {
        let (base, _) = serve(|path, _, _| if path.starts_with("/usher") { (404, String::new()) } else { (200, TOKEN.into()) });
        assert_eq!(at(&base).live_url("a", Quality::Auto), Err(Error::Unplayable("this stream has ended".into())));
        let (base, _) = serve(|path, _, _| if path.starts_with("/usher") { (403, String::new()) } else { (200, TOKEN.into()) });
        assert!(at(&base).live_url("a", Quality::P720).unwrap().contains("/usher/api/channel/hls/a.m3u8?"));
    }

    #[test]
    fn an_answer_without_its_list_is_an_error_not_an_empty_page() {
        let (base, _) = serve(|_, _, _| (200, r#"{"data":{"streams":null,"users":null},"errors":[{"message":"service timeout"}]}"#.into()));
        let t = at(&base);
        assert!(matches!(top(&t), Err(Error::Answer(_))));
        assert!(matches!(t.channels(&["a".into()]), Err(Error::Answer(_))));
    }

    #[test]
    fn the_popular_lives_come_with_their_categories() {
        let node = r#"{"node":{"title":"t","viewersCount":3,"broadcaster":{"login":"a"}}}"#;
        let answer = format!(
            r#"{{"data":{{"streams":{{"edges":[{node}]}},"games":{{"edges":[{{"node":{{"name":"g","displayName":"G","streams":{{"edges":[{node},{node}]}}}}}},{{"node":{{"name":"h","streams":null}}}}]}}}}}}"#
        );
        let (base, asked) = serve(move |_, _, _| (200, answer.clone()));
        let Popular { top, categories } = at(&base).popular(Language::default(), 1, 2, 2).unwrap();
        assert_eq!(top.len(), 1);
        assert_eq!(categories.iter().map(|(n, s)| (n.as_str(), s.len())).collect::<Vec<_>>(), [("G", 2), ("h", 0)]);
        assert_eq!(asked.lock().unwrap().len(), 1);
    }

    #[test]
    fn the_video_of_a_live_still_going_has_its_picture() {
        let (base, _) = serve(|_, _, _| {
            let user = r#"{"login":"a","stream":{"previewImageURL":"https://x/live.jpg"},"videos":{"edges":[
                {"node":{"id":"2","previewThumbnailURL":"https://x/_404/404_processing_640x360.png"}},
                {"node":{"id":"1","previewThumbnailURL":"https://x/1.jpg"}}]}}"#;
            (200, format!(r#"{{"data":{{"user":{user}}}}}"#))
        });
        let page = at(&base).channel_page("a").unwrap().unwrap();
        assert_eq!(page.videos.iter().map(|v| v.thumbnail.as_str()).collect::<Vec<_>>(), ["https://x/live.jpg", "https://x/1.jpg"]);
    }

    #[test]
    fn lives_are_asked_in_the_language_chosen() {
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let seen = bodies.clone();
        let (base, _) = serve(move |_, _, body| {
            seen.lock().unwrap().push(serde_json::from_str::<Value>(body).unwrap()["variables"]["languages"].clone());
            (200, TOP.into())
        });
        let t = at(&base);
        for label in ["Toutes", "Français"] {
            let language = Language::from_kept(label).unwrap();
            t.popular(language, 1, 0, 0).unwrap();
            t.game_streams("g", language, 1).unwrap();
        }
        assert_eq!(*bodies.lock().unwrap(), [json!(null), json!(null), json!(["FR"]), json!(["FR"])]);
        assert_eq!(Language::from_kept("Klingon"), None);
    }

    #[test]
    fn a_channel_page_has_its_clips_and_its_next_live() {
        let (base, _) = serve(|_, _, _| {
            let user = r#"{"login":"a","displayName":"A","profileImageURL":"https://x/a.png",
                "clips":{"edges":[{"node":{"slug":"S","title":"Oups","viewCount":7,"durationSeconds":31}},{"node":{"slug":""}}]},
                "channel":{"schedule":{"nextSegment":{"startAt":"2026-12-28T12:00:00Z","title":"Culture"}}}}"#;
            (200, format!(r#"{{"data":{{"user":{user}}}}}"#))
        });
        let page = at(&base).channel_page("a").unwrap().unwrap();
        assert_eq!(page.clips.len(), 1);
        assert_eq!((page.clips[0].title.as_str(), page.clips[0].seconds, page.clips[0].channel.as_str()), ("Oups", 31, "A"));
        assert_eq!(page.next, Some(Planned { at: "2026-12-28T12:00:00Z".into(), title: "Culture".into() }));
        assert!(page.videos.is_empty());
    }

    #[test]
    fn a_channel_page_without_clips_or_schedule_still_shows() {
        let (base, _) = serve(|_, _, _| {
            (200, r#"{"data":{"user":{"login":"a","clips":null,"channel":{"schedule":null}}},"errors":[{"message":"service timeout"}]}"#.into())
        });
        let page = at(&base).channel_page("a").unwrap().unwrap();
        assert_eq!((page.clips.len(), page.next), (0, None));
    }

    #[test]
    fn a_clip_plays_from_its_file_of_the_quality_chosen() {
        let clip = r#"{"videoQualities":[{"frameRate":60,"quality":"1080","sourceURL":"https://x/1080.mp4"},{"frameRate":60,"quality":"720","sourceURL":"https://x/720.mp4"},
            {"frameRate":30,"quality":"360","sourceURL":"https://x/360.mp4"}],"playbackAccessToken":{"value":"{\"a\":1}","signature":"s"}}"#;
        let (base, _) = serve(move |_, _, _| (200, format!(r#"{{"data":{{"clip":{clip}}}}}"#)));
        let t = at(&base);
        for (quality, file) in [(Quality::Auto, "720"), (Quality::Source, "1080"), (Quality::P480, "360"), (Quality::P160, "360")] {
            assert_eq!(t.clip_url("S", quality).unwrap(), format!("https://x/{file}.mp4?sig=s&token=%7B%22a%22%3A1%7D"), "{quality:?}");
        }
        let (base, _) = serve(|_, _, _| (200, r#"{"data":{"clip":null}}"#.into()));
        assert_eq!(at(&base).clip_url("S", Quality::Auto), Err(Error::Unplayable("it is no longer on Twitch".into())));
    }

    #[test]
    fn videos_come_in_the_order_asked_without_those_gone() {
        let (base, asked) = serve(|_, _, _| {
            (
                200,
                r#"{"data":{"v1":{"id":"1","title":"un","owner":{"displayName":"A"}},"v2":null,"v3":{"id":"3","previewThumbnailURL":"https://x/_404/a.png"}}}"#
                    .into(),
            )
        });
        let t = at(&base);
        let v = t.videos(&["3".into(), "2".into(), "1".into()]).unwrap();
        assert_eq!(v.iter().map(|v| (v.id.as_str(), v.channel.as_str(), v.thumbnail.as_str())).collect::<Vec<_>>(), [("3", "", ""), ("1", "A", "")]);
        assert!(t.videos(&["1) { id } x: video(id: 2".into()]).unwrap().is_empty());
        assert_eq!(asked.lock().unwrap().len(), 1, "nothing asked for what isn't an id");
    }

    #[test]
    fn a_search_finds_categories_even_without_channels() {
        let (base, _) =
            serve(|_, _, _| (200, r#"{"data":{"searchUsers":{"edges":[]},"searchCategories":{"edges":[{"node":{"name":"Minecraft"}}]},"users":[]}}"#.into()));
        let f = at(&base).search("minecraft").unwrap();
        assert_eq!((f.channels.len(), f.games[0].name.as_str()), (0, "Minecraft"));
    }

    #[test]
    fn the_sharpest_storyboard_is_taken() {
        let text = r#"[{"count":200,"width":160,"rows":40,"images":["l.jpg"],"interval":195,"quality":"low","cols":5,"height":90},
            {"count":200,"width":220,"rows":10,"images":["h0.jpg","h1.jpg"],"interval":1.5,"quality":"high","cols":5,"height":124}]"#;
        let b = parse_storyboard("https://x/v/storyboards/1-info.json", text).unwrap();
        assert_eq!(b.sheets, ["https://x/v/storyboards/h0.jpg", "https://x/v/storyboards/h1.jpg"]);
        assert_eq!((b.cols, b.rows, b.size, b.count, b.interval_ms), (5, 10, (220, 124), 200, 1500));
        assert_eq!(parse_storyboard("https://x/a.json", "[]"), None);
        assert_eq!(parse_storyboard("https://x/a.json", &text.replace("h0.jpg", "../../x.jpg")), None);
    }

    #[test]
    fn links_to_videos() {
        for link in ["https://www.twitch.tv/videos/123?t=1h", "twitch.tv/videos/123", "video/123"] {
            assert_eq!(as_video(link).as_deref(), Some("123"), "{link}");
        }
        for other in ["zerator", "video/", "video/12a", "https://www.twitch.tv/zerator", "https://x.com/videos/123"] {
            assert_eq!(as_video(other), None, "{other}");
        }
    }

    #[test]
    fn emojis_leave_no_hole_in_a_title() {
        assert_eq!(plain("\u{1F534} EN LIVE \u{2705}\u{FE0F} jour 13 \u{1F1EB}\u{1F1F7}!drops"), "EN LIVE jour 13 !drops");
        assert_eq!(plain("  Speedrun d'\u{E9}t\u{E9}  "), "Speedrun d'\u{E9}t\u{E9}");
        assert_eq!(plain("\u{914D}\u{4FE1}\u{4E2D}\u{3000}\u{FF01}"), "\u{914D}\u{4FE1}\u{4E2D}\u{3000}\u{FF01}");
    }

    #[test]
    fn errors_are_told_without_what_the_network_layer_says() {
        let e: Error = matte_http::Error::Network("Dns Failed: resolve dns name".into()).into();
        assert_eq!(e.to_string(), "Twitch isn't answering: check the box's connection");
        crate::lang::set("fr");
        assert_eq!(e.to_string(), "Twitch ne répond pas : vérifie la connexion de la box");
        assert!(!Error::Answer("service error".into()).to_string().contains("service error"));
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;

    #[test]
    #[ignore = "reaches twitch.tv"]
    fn every_query_answers() {
        let t = Twitch::default();
        // The sizes the pages ask for: Twitch refuses past a limit.
        let Popular { top, categories } = t.popular(Language::default(), 24, 6, 16).expect("popular lives");
        eprintln!("top: {:?}", top.iter().map(|s| (&s.login, s.viewers, &s.game)).collect::<Vec<_>>());
        eprintln!("categories: {:?}", categories.iter().map(|(n, s)| (n, s.len())).collect::<Vec<_>>());
        assert!(top.len() > 10 && categories.len() == 6 && categories.iter().all(|(_, s)| !s.is_empty()));
        let games = t.top_games(60).expect("top games");
        eprintln!("games: {:?}", games.iter().map(|g| (&g.name, g.viewers, &g.box_art)).collect::<Vec<_>>());
        assert!(games.len() > 50);
        let gs = t.game_streams(&games[0].name, Language::default(), 48).expect("game streams");
        assert!(gs.len() > 16);
        for language in &Language::ALL[1..] {
            let lives = t.popular(*language, 24, 6, 16).expect("lives in a language");
            assert!(!lives.top.is_empty(), "{language:?}");
        }
        eprintln!("in {}: {}", games[0].name, gs.len());
        let ch = t.channels(&[top[0].login.clone(), "zerator".into()]).expect("channels");
        eprintln!("channels: {:?}", ch.iter().map(|c| (&c.login, c.followers, c.live.is_some())).collect::<Vec<_>>());
        let found = t.search("zerator").expect("search");
        eprintln!("search: {:?}", found.channels.iter().take(5).map(|c| &c.login).collect::<Vec<_>>());
        let minecraft = t.search("minecraft").expect("search a category");
        assert!(minecraft.games.iter().any(|g| g.name == "Minecraft"));
        let by_address = t.search("https://www.twitch.tv/zerator").expect("search by address");
        assert!(by_address.channels.len() > 1 && by_address.channels.iter().any(|c| c.login == "zerator"));
        if let Some(off) = found.channels.iter().find(|c| c.live.is_none()) {
            assert_eq!(t.live_url(&off.login, Quality::Auto), Err(Error::Unplayable("this stream has ended".into())), "{}", off.login);
        }
        let page = t.channel_page(&top[0].login).expect("channel page").expect("a channel");
        eprintln!("videos: {:?}", page.videos.iter().take(3).map(|v| (&v.id, v.seconds, &v.published)).collect::<Vec<_>>());
        let live = t.live_url(&top[0].login, Quality::Auto).expect("live url");
        eprintln!("LIVE {live}");
        for q in [Quality::Source, Quality::P720, Quality::P480, Quality::P160] {
            let one = t.live_url(&top[0].login, q).expect("a rendition's url");
            assert!(one.contains("playlist.ttvnw.net"), "{q:?}: {}", one.split('?').next().unwrap_or_default());
        }
        // The latest that isn't kept for subscribers, of the first channels.
        let mut played = false;
        let mut videos = Vec::new();
        for s in top.iter().take(5) {
            if let Ok(Some(p)) = t.channel_page(&s.login) {
                videos.extend(p.videos.into_iter().take(3));
            }
        }
        for v in &videos {
            match t.video_url(&v.id, Quality::P720) {
                Ok(small) => {
                    assert!(!small.starts_with(USHER), "{}", small.split('?').next().unwrap_or_default());
                    played = true;
                    break;
                }
                Err(e) => eprintln!("video {}: {e}", v.id),
            }
        }
        assert!(played, "no video plays");
        let ids: Vec<String> = videos.iter().take(4).map(|v| v.id.clone()).collect();
        assert_eq!(t.videos(&ids).expect("videos by id").iter().map(|v| &v.id).collect::<Vec<_>>(), ids.iter().collect::<Vec<_>>());
        let boards = videos.iter().rev().filter_map(|v| t.storyboard(&t.moments(&v.id).ok()?.1)).collect::<Vec<_>>();
        eprintln!("storyboards: {} of {}, {:?}", boards.len(), videos.len(), boards.first().map(|b| (b.sheets.len(), b.size, b.interval_ms)));
        assert!(!boards.is_empty());
        assert!(t.picture(&boards[0].sheets[0], LIMIT).is_some_and(|p| image::load_from_memory(&p).is_ok()));
        let clips = t.channel_page("zerator").expect("a page").expect("a channel").clips;
        assert!(!clips.is_empty());
        let file = t.clip_url(&clips[0].slug, Quality::P360).expect("a clip's file");
        let start = t.http.get(&file, &vec![("Range".into(), "bytes=0-1023".into())], 1 << 20).expect("the start of a clip's file");
        assert_eq!((start.len(), &start[4..8]), (1024, &b"ftyp"[..]));
    }
}
