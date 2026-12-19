//! Twitch, as the app reads it: its GraphQL API (`gql.twitch.tv`), the one
//! Twitch's own web player uses, and the HLS playlists of its video
//! service (`usher.ttvnw.net`), which the system player reads itself.
//!
//! No sign-in: everything here is what anyone sees on twitch.tv without an
//! account. The channels the viewer follows are kept by the app
//! (`crate::follows`), not by Twitch.
//!
//! Every call blocks: run them off the UI thread.

use matte_http::{Client, Error};
use serde_json::{json, Value};

/// The Client-ID of Twitch's own web player: the GraphQL API answers it
/// without an account (as streamlink and other players do).
const CLIENT_ID: &str = "kimne78kx3ncx6brgo4mv6wki5h1ko";
const GQL: &str = "https://gql.twitch.tv/gql";
const USHER: &str = "https://usher.ttvnw.net";
/// The most an answer may weigh.
const LIMIT: u64 = 4 << 20;
/// How many streams, categories or videos a page asks for.
pub const PAGE: usize = 40;

/// Thumbnails are asked at this size (16:9), box art at its own.
const THUMB: (u32, u32) = (640, 360);
const BOX_ART: (u32, u32) = (285, 380);
const AVATAR: u32 = 150;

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
}

/// What a channel's page shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChannelPage {
    pub channel: Channel,
    pub videos: Vec<Video>,
}

#[derive(Clone, Default)]
pub struct Twitch {
    http: Client,
}

/// The fields of a stream, wherever one is asked for.
fn stream_fields() -> String {
    format!(
        "id title viewersCount previewImageURL(width: {w}, height: {h}) \
         broadcaster {{ login displayName profileImageURL(width: 70) }} game {{ name displayName }}",
        w = THUMB.0,
        h = THUMB.1
    )
}

fn user_fields() -> String {
    format!(
        "login displayName description profileImageURL(width: {a}) followers {{ totalCount }} \
         stream {{ id title viewersCount previewImageURL(width: {w}, height: {h}) game {{ name displayName }} }}",
        a = AVATAR,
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
        title: s(v, &["title"]),
        game: or(s(v, &["game", "displayName"]), &s(v, &["game", "name"])),
        viewers: n(v, &["viewersCount"]),
        thumbnail: s(v, &["previewImageURL"]),
        avatar: s(v, &["broadcaster", "profileImageURL"]),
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
        title: s(v, &["stream", "title"]),
        game: or(s(v, &["stream", "game", "displayName"]), &s(v, &["stream", "game", "name"])),
        viewers: n(v, &["stream", "viewersCount"]),
        thumbnail: s(v, &["stream", "previewImageURL"]),
        avatar: avatar.clone(),
    });
    Some(Channel { login, name, description: s(v, &["description"]), avatar, followers: n(v, &["followers", "totalCount"]), live })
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
        title: s(v, &["title"]),
        game: or(s(v, &["game", "displayName"]), &s(v, &["game", "name"])),
        seconds: n(v, &["lengthSeconds"]),
        views: n(v, &["viewCount"]),
        published: s(v, &["publishedAt"]),
        thumbnail: s(v, &["previewThumbnailURL"]),
    })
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

/// A login as Twitch accepts it: letters, digits and `_`, lower case.
/// Also the last part of a twitch.tv address, with or without its
/// query or a trailing `/`.
pub fn as_login(typed: &str) -> Option<String> {
    let l = typed.trim().trim_start_matches('@').to_lowercase();
    let l = l.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
    let l = l.rsplit('/').next().unwrap_or(l).to_string();
    (!l.is_empty() && l.len() <= 25 && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).then_some(l)
}

/// The most a picture may be tall, by the viewer's choice. Without one
/// (`Source`) the system player takes the best the playlist offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Quality {
    /// The master playlist: the player starts at the best and comes down
    /// when the network can't keep up.
    #[default]
    Auto,
    P720,
    P480,
}

impl Quality {
    pub const ALL: [Quality; 3] = [Quality::Auto, Quality::P720, Quality::P480];

    pub fn label(self) -> &'static str {
        match self {
            Quality::Auto => "Auto",
            Quality::P720 => "720p",
            Quality::P480 => "480p",
        }
    }

    pub fn max_height(self) -> Option<u32> {
        match self {
            Quality::Auto => None,
            Quality::P720 => Some(720),
            Quality::P480 => Some(480),
        }
    }

    pub fn next(self) -> Quality {
        let i = Self::ALL.iter().position(|q| *q == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    pub fn from_label(s: &str) -> Option<Quality> {
        match s.trim() {
            // Its name before the player could come down by itself.
            "Source" => Some(Quality::Auto),
            s => Self::ALL.into_iter().find(|q| q.label() == s),
        }
    }
}

/// A rendition with pictures in a master playlist.
#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    pub url: String,
    pub bandwidth: u64,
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
            let height = get("RESOLUTION").and_then(|r| r.split_once('x')).and_then(|(_, h)| h.parse().ok());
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

impl Twitch {
    fn headers() -> Vec<(String, String)> {
        vec![("Client-ID".into(), CLIENT_ID.into())]
    }

    /// One GraphQL query; its `data`, or the first error as a network error.
    fn query(&self, query: &str, variables: Value) -> Result<Value, Error> {
        let body = json!({ "query": query, "variables": variables }).to_string();
        let bytes = self.http.post(GQL, &Self::headers(), &body, LIMIT)?;
        let v: Value = serde_json::from_slice(&bytes).map_err(|e| Error::Network(format!("Twitch answered something unexpected: {e}")))?;
        if let Some(e) = v["errors"].as_array().and_then(|e| e.first()) {
            if v["data"].is_null() {
                return Err(Error::Network(format!("Twitch: {}", s(e, &["message"]))));
            }
            log::warn!("twitch: partial answer: {}", s(e, &["message"]));
        }
        Ok(v["data"].clone())
    }

    /// The live channels with the most viewers.
    pub fn top_streams(&self, first: usize) -> Result<Vec<Stream>, Error> {
        let q = format!("query($first: Int!) {{ streams(first: $first, options: {{ sort: VIEWER_COUNT }}) {{ edges {{ node {{ {} }} }} }} }}", stream_fields());
        let d = self.query(&q, json!({ "first": first }))?;
        Ok(nodes(&d["streams"]).filter_map(parse_stream).collect())
    }

    /// The categories with the most viewers.
    pub fn top_games(&self, first: usize) -> Result<Vec<Game>, Error> {
        let q = format!(
            "query($first: Int!) {{ games(first: $first, options: {{ sort: VIEWER_COUNT }}) {{ edges {{ node {{ name displayName viewersCount boxArtURL(width: {w}, height: {h}) }} }} }} }}",
            w = BOX_ART.0,
            h = BOX_ART.1
        );
        let d = self.query(&q, json!({ "first": first }))?;
        Ok(nodes(&d["games"]).filter_map(parse_game).collect())
    }

    /// A category's live channels, the most watched first.
    pub fn game_streams(&self, name: &str, first: usize) -> Result<Vec<Stream>, Error> {
        let q = format!(
            "query($name: String!, $first: Int!) {{ game(name: $name) {{ streams(first: $first, options: {{ sort: VIEWER_COUNT }}) {{ edges {{ node {{ {} }} }} }} }} }}",
            stream_fields()
        );
        let d = self.query(&q, json!({ "name": name, "first": first }))?;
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
            out.extend(d["users"].as_array().into_iter().flatten().filter_map(parse_channel));
        }
        Ok(out)
    }

    /// Channels whose name matches `text`; the one with exactly that login
    /// first, if there is one.
    pub fn search(&self, text: &str) -> Result<Vec<Channel>, Error> {
        let q = format!("query($q: String!, $first: Int!) {{ searchUsers(userQuery: $q, first: $first) {{ edges {{ node {{ {} }} }} }} }}", user_fields());
        let found = self.query(&q, json!({ "q": text, "first": 30 }));
        let mut out: Vec<Channel> = match &found {
            Ok(d) => nodes(&d["searchUsers"]).filter_map(parse_channel).collect(),
            Err(e) => {
                log::warn!("twitch: search: {e}");
                Vec::new()
            }
        };
        if let Some(login) = as_login(text) {
            if !out.iter().any(|c| c.login == login) {
                if let Ok(mut exact) = self.channels(&[login]) {
                    out.splice(0..0, exact.drain(..));
                }
            }
        }
        match (found, out.is_empty()) {
            (Err(e), true) => Err(e),
            _ => Ok(out),
        }
    }

    /// A channel and its latest past broadcasts.
    pub fn channel_page(&self, login: &str) -> Result<Option<ChannelPage>, Error> {
        let q = format!(
            "query($login: String!, $first: Int!) {{ user(login: $login) {{ {} videos(first: $first, sort: TIME) {{ edges {{ node {{ \
             id title lengthSeconds viewCount publishedAt previewThumbnailURL(width: {w}, height: {h}) game {{ name displayName }} }} }} }} }} }}",
            user_fields(),
            w = THUMB.0,
            h = THUMB.1
        );
        let d = self.query(&q, json!({ "login": login, "first": PAGE }))?;
        let Some(channel) = parse_channel(&d["user"]) else { return Ok(None) };
        let videos = nodes(&d["user"]["videos"]).filter_map(parse_video).collect();
        Ok(Some(ChannelPage { channel, videos }))
    }

    /// The playback token Twitch's web player gets for a live channel or
    /// a video: `(value, signature)`.
    fn token(&self, login: Option<&str>, video: Option<&str>) -> Result<(String, String), Error> {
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
                "playerType": "embed",
            }),
        )?;
        let t = if login.is_some() { &d["streamPlaybackAccessToken"] } else { &d["videoPlaybackAccessToken"] };
        let (value, sig) = (s(t, &["value"]), s(t, &["signature"]));
        if value.is_empty() || sig.is_empty() {
            return Err(Error::Network("Twitch gave no playback token".into()));
        }
        Ok((value, sig))
    }

    /// The HLS playlist of a live channel, for the system player. The
    /// token is short-lived and public (what twitch.tv shows anyone), and
    /// Twitch takes it only in the URL.
    pub fn live_url(&self, login: &str, quality: Quality) -> Result<String, Error> {
        let (token, sig) = self.token(Some(login), None)?;
        let master = format!(
            "{USHER}/api/channel/hls/{login}.m3u8?{}",
            usher_params(
                ("token", &token),
                ("sig", &sig),
                &[("fast_bread", "true"), ("player_backend", "mediaplayer"), ("playlist_include_framerate", "true")]
            )
        );
        Ok(self.rendition(master, quality))
    }

    /// The HLS playlist of a past broadcast.
    pub fn video_url(&self, id: &str, quality: Quality) -> Result<String, Error> {
        let (token, sig) = self.token(None, Some(id))?;
        let master = format!("{USHER}/vod/{id}.m3u8?{}", usher_params(("nauth", &token), ("nauthsig", &sig), &[("player_backend", "mediaplayer")]));
        Ok(self.rendition(master, quality))
    }

    /// The system player always takes the richest rendition of a master
    /// playlist: for a smaller one, its own playlist is given instead.
    /// The master playlist if that fails, so that it plays anyway.
    fn rendition(&self, master: String, quality: Quality) -> String {
        if quality == Quality::Auto {
            return master;
        }
        let text = match self.http.get(&master, &Vec::new(), LIMIT) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) => {
                log::warn!("twitch: the renditions: {e}");
                return master;
            }
        };
        match choose(&variants(&text), quality) {
            Some(v) => {
                log::info!("twitch: playing {}p at {} b/s", v.height, v.bandwidth);
                v.url.clone()
            }
            None => master,
        }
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
        assert_eq!(Quality::P480.next(), Quality::Auto);
        assert_eq!(Quality::from_label("Source\n"), Some(Quality::Auto), "as it was kept before");
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;

    #[test]
    #[ignore = "reaches twitch.tv"]
    fn every_query_answers() {
        let t = Twitch::default();
        let top = t.top_streams(5).expect("top streams");
        eprintln!("top: {:?}", top.iter().map(|s| (&s.login, s.viewers, &s.game)).collect::<Vec<_>>());
        assert!(!top.is_empty());
        let games = t.top_games(5).expect("top games");
        eprintln!("games: {:?}", games.iter().map(|g| (&g.name, g.viewers, &g.box_art)).collect::<Vec<_>>());
        assert!(!games.is_empty());
        let gs = t.game_streams(&games[0].name, 5).expect("game streams");
        eprintln!("in {}: {}", games[0].name, gs.len());
        let ch = t.channels(&[top[0].login.clone(), "zerator".into()]).expect("channels");
        eprintln!("channels: {:?}", ch.iter().map(|c| (&c.login, c.followers, c.live.is_some())).collect::<Vec<_>>());
        let found = t.search("zerator").expect("search");
        eprintln!("search: {:?}", found.iter().take(5).map(|c| &c.login).collect::<Vec<_>>());
        let page = t.channel_page(&top[0].login).expect("channel page").expect("a channel");
        eprintln!("videos: {:?}", page.videos.iter().take(3).map(|v| (&v.id, v.seconds, &v.published)).collect::<Vec<_>>());
        let live = t.live_url(&top[0].login, Quality::Auto).expect("live url");
        eprintln!("LIVE {live}");
        let small = t.live_url(&top[0].login, Quality::P480).expect("480p live url");
        assert!(small.contains("playlist.ttvnw.net"), "{small}");
        if let Some(v) = page.videos.first() {
            eprintln!("VOD {}", t.video_url(&v.id, Quality::Auto).expect("video url"));
            let small = t.video_url(&v.id, Quality::P720).expect("720p video url");
            assert!(!small.starts_with(USHER), "{small}");
        }
    }
}
