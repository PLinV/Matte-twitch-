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
pub fn as_login(typed: &str) -> Option<String> {
    let l = typed.trim().trim_start_matches('@').to_lowercase();
    let l = l.rsplit('/').next().unwrap_or(&l).to_string();
    (!l.is_empty() && l.len() <= 25 && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).then_some(l)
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
    pub fn live_url(&self, login: &str) -> Result<String, Error> {
        let (token, sig) = self.token(Some(login), None)?;
        Ok(format!(
            "{USHER}/api/channel/hls/{login}.m3u8?{}",
            usher_params(&token, &sig, &[("fast_bread", "true"), ("player_backend", "mediaplayer"), ("playlist_include_framerate", "true")])
        ))
    }

    /// The HLS playlist of a past broadcast.
    pub fn video_url(&self, id: &str) -> Result<String, Error> {
        let (token, sig) = self.token(None, Some(id))?;
        let mut p = usher_params(&token, &sig, &[("player_backend", "mediaplayer")]);
        // Videos name their token `nauth`.
        p = p.replacen("token=", "nauth=", 1).replacen("sig=", "nauthsig=", 1);
        Ok(format!("{USHER}/vod/{id}.m3u8?{p}"))
    }
}

fn usher_params(token: &str, sig: &str, extra: &[(&str, &str)]) -> String {
    let mut p = vec![
        ("allow_source".to_string(), "true".to_string()),
        ("allow_audio_only".into(), "true".into()),
        // H.264: what every box decodes.
        ("supported_codecs".into(), "avc1".into()),
        ("p".into(), (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(1) % 9_999_999).to_string()),
        ("sig".into(), sig.to_string()),
        ("token".into(), token.to_string()),
    ];
    p.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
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
        assert_eq!(as_login("two words"), None);
        assert_eq!(as_login(""), None);
    }

    #[test]
    fn tokens_are_encoded_in_the_url() {
        let p = usher_params("{\"a\":1}", "abc", &[]);
        assert!(p.contains("token=%7B%22a%22%3A1%7D"));
        assert!(p.contains("sig=abc"));
        assert!(p.contains("supported_codecs=avc1"));
    }
}
