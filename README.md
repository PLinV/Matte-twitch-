# Twitch for Matte

[En français](README.fr.md)

**Watch Twitch on a [Matte](https://github.com/RichardDorian/Matte) box: live streams, categories, the channels you follow, their videos and their clips, played with the system's player.**

![The home page: your channels in large circles, the live ones ringed in red, with Resume, Popular streams, Categories and Search below](docs/screenshots/en/home.png)

> [!WARNING]
> Tried against the real Twitch and in Matte's QEMU VM, not on a real box yet.
> It needs changes to Matte's player that are not in Matte yet (see below).
> The screenshots are rendered without a box, with made-up channels. See also the
> [known limitations](#known-limitations).

## Installing it

On the box: **App Store > the cog at the top right > Add a repository**, type
`plinv/matte-twitch-` (with the hyphen at the end) and confirm. Twitch then appears in the App
Store: open it, then **Install**.

## What it does

| | |
|---|---|
| ![Popular streams: the selected stream shown large with its picture, the rows of streams below](docs/screenshots/en/live.png) | ![The page of a live channel: its stream shown large, Watch live, Follow, its videos](docs/screenshots/en/channel.png) |
| Popular streams: the selected stream shown large, one row per category | A channel's page: its stream, Follow, its videos |
| ![The categories: the cover of the selected category, the rows of covers](docs/screenshots/en/games.png) | ![One row down: the banner follows the selection](docs/screenshots/en/live-row.png) |
| The categories | The banner follows the selection, row after row |
| ![The Resume page: the selected video shown large with the point where it resumes, and a progress bar on every card](docs/screenshots/en/resume.png) | ![A category: the Language button above its streams](docs/screenshots/en/game.png) |
| Resume: the videos you started, with their progress | A category, with a choice of language for its streams |

The home page takes after the "Who's watching?" screen of the Jellyfin app: a soft light from
above, a large title, large circles and pill-shaped buttons. The other pages are browsed like a
streaming app: whatever is selected is shown large at the top (its picture as the background, its
title, its channel, its viewers) and rows of cards scroll below.

- **The home page**: the channels you follow in large circles (ringed in red when they are live,
  those first), "Add a channel", then buttons: Resume (once a video has been started), Popular
  streams, Categories, Search. The channels you follow are kept on the box, without a Twitch
  account. A channel that Twitch no longer knows (renamed, closed) stays there, marked
  "Not found": its page lets you unfollow it.
- **Resume**: the videos you started, the last one watched first, with a bar showing how far you
  got. The last ten are also in a "Resume" row on Matte's home screen: OK on one starts the video
  again directly.
- **Popular streams**: the top streams right now, then one row per category among the most watched.
- **Categories**: the most watched games and categories; a category shows its streams, the most
  watched ones, then those worth a look.
- **Language** (on Popular streams and in a category): all, French, English, Spanish, German,
  Italian, Portuguese or Japanese. The choice is kept on the box.
- **Search**: a search bar at the top right of every page (up arrow), and a large one on the
  Search page. OK opens Matte's keyboard; you can look for a channel by its name or its twitch.tv
  address, or for a category. Live channels come first, unless you typed the exact name of a
  category.
- **A channel's page**: Watch live, Follow, Quality, its recent videos and its most viewed clips
  of the month. When it is offline, it announces the next stream if the channel has filled in its
  schedule.

A stream says how long it has been live.

The app is in French when the box is, in English otherwise, and follows a change of language
without being restarted. The channels' titles and descriptions stay as they wrote them.

A page left on screen updates every two minutes, and when you come back from the player; the
selection stays on the same card. If Twitch doesn't answer, the page keeps what it was showing, or
offers to try again. While a stream or a video is starting, Back cancels.

Streams and videos go through Matte's player (HLS, H.264), with its screen, its controls and its
Info panel.

**Quality** (on a channel's page): a list, Auto, Source, 1080p, 720p, 480p, 360p or 160p; the
choice is kept on the box for all streams and videos. In Auto, the app gives the player every
quality of a stream or a video; otherwise, it gives the playlist of that quality directly: the
channel's best one for Source, the best one that doesn't exceed that height for the others (or the
smallest one the channel has). The source of a 1080p60 stream needs about 8.4 Mb/s, 720p about
4 Mb/s, 480p about 1.5 Mb/s and 160p less than 0.3 Mb/s.

A video that is for the channel's subscribers only, or that Twitch doesn't show in the box's
country, says so instead of letting the player fail.

A clip is a file in a single quality, which doesn't adapt to the bandwidth: in Auto, the app takes
the 720p one.

A video resumes where you left it (except near its beginning or its end); the app keeps the
position of the last 200 videos watched. Its chapters (one per game or category) are on the
player's bar, and a small picture shows where you are heading when you skip forward or back. When
Twitch takes too long to provide them, the video starts without them.

> [!NOTE]
> What follows depends on Matte. The changes in two branches of PLinV/Matte are not in Matte yet;
> they are proposed in
> [RichardDorian/Matte#197](https://github.com/RichardDorian/Matte/pull/197) (the player) and
> [RichardDorian/Matte#196](https://github.com/RichardDorian/Matte/pull/196) (the fonts):
>
> - [`fix/hls-reload`](https://github.com/PLinV/Matte/tree/fix/hls-reload), the player:
>   a stream no longer stutters when the network keeps up (the playlist is read again at the pace
>   of its 2 s segments, with 10 s of buffer), picks up again after an ad (see below), and a
>   channel in fragmented MP4 (some of Twitch's streams) opens instead of loading forever; in
>   Auto, streams and videos alike lower their quality by themselves when bandwidth runs short.
>   A video has its duration and its progress bar, you can skip anywhere in it, a passage that
>   Twitch mutes during playback is no longer skipped, and the duration of the video of an ongoing
>   stream grows with it.
> - [`fix/polices-apps`](https://github.com/PLinV/Matte/tree/fix/polices-apps): titles and names
>   in Japanese, Korean or Chinese are displayed.
>
> Without them, the player always takes the best quality, a stream in Auto may stutter (720p or
> 480p helps), a video plays like a live stream, from its beginning, without skipping past what is
> loaded and without resuming, and those scripts stay blank.

### Remote control

| Button | What it does |
|---|---|
| Arrows | Move within a row, go from one row to another |
| OK | Open a channel or a category; press a button |
| Play | On a stream, or on its channel's buttons: watch it right away |
| Back | Previous page; cancels a start; on the home page, quits the app |

A `twitch:<channel>` or `twitch://channel/<channel>` link opens the channel's page directly, and
`twitch:video/<number>` starts a video. The app also opens the twitch.tv addresses of a channel or
a video that another app sends it.

## How it talks to Twitch

Without an account: the app reads what twitch.tv shows to everyone, through the GraphQL API of
Twitch's web player (`gql.twitch.tv`), then asks for the playback token of a stream or a video and
gives the player the HLS playlist from `usher.ttvnw.net`. That is what streamlink and the other
third-party players do. It is not the official API (Helix): Twitch can change it without notice.
The token is public and only lasts a few minutes. Twitch only accepts it in the address, so it
shows up in the player's Info panel.

What the app copes with without an update:

- **Twitch changes the identifier (Client-ID) of its web player**: if Twitch refuses the app's
  own, the app reads the one given by the twitch.tv page and carries on with it.
- **A passing refusal** (network down, Twitch overloaded): the request is made once more.
- **Twitch refuses the playback token for one type of player**: the app asks again as the next
  one (embedded, site, popout).

**Ads.** Twitch inserts its ads into a stream's playlist, with their own picture format and their
own timings, which Matte's player cannot chain with the stream. It therefore leaves them out: the
picture stops for the length of the ad, minus what was already loaded in advance, then the stream
picks up again. The app asks for the embedded player's token, which Twitch usually lets in without
an ad; with the one of the twitch.tv page, about one popular stream in two starts with an ad.
Tried in Matte's VM with the latter: the ad is skipped, then the stream plays at 30 frames/s.

## Known limitations

**What depends on Matte**

- Without the two branches of PLinV/Matte mentioned above (pending in Matte's pull requests
  [196](https://github.com/RichardDorian/Matte/pull/196) and
  [197](https://github.com/RichardDorian/Matte/pull/197)), the app works poorly: a stream in Auto
  may stutter, streams in fragmented MP4 (some of Twitch's, and more and more of them) load
  forever, a video plays like a live stream, and names in Japanese, Korean or Chinese stay blank.
- Matte's player reads a stream as a single piece: it cannot switch from one picture format to
  another during playback. Hence the next two limitations.
- **During an ad, the picture stays frozen** for the length of the ad (minus what was loaded in
  advance), with no sound, then the stream picks up again. The ad is not shown. Only ads at the
  beginning of a stream have been seen for real; those that come in the middle take the same path,
  but have not been observed.
- **In Auto, a stream in fragmented MP4 keeps the quality chosen at the start**: Twitch gives each
  quality of these channels its own initialization section, which the player cannot take in along
  the way. If the bandwidth drops afterwards, it stutters: choose 720p or 480p. Streams in MPEG-TS
  do change quality during playback.
- **At the start, a whole segment has to load first** (10 s of footage for a video): the screen
  stays black meanwhile. At 0.5 MB/s, a 1080p60 video resumed partway took between 20 and 26 s to
  appear; a lower quality has less to load.
- A stream is joined 10 s behind its live edge: it lags further behind than on twitch.tv.
- No chat: Matte's player takes the whole screen, an app cannot show anything beside it.
- No alert when a channel you follow goes live: the app doesn't run once it is closed.
- Emojis are removed from titles: Matte's fonts have none.
- **This version needs a Matte newer than 0.3.1-beta.1**: the one where apps are opened through
  "intents" (on its main branch since 25 December 2026). An older Matte refuses to install it.

**What depends on Twitch**

- The app goes through the API of Twitch's web player, not the official API. It won't hold without
  an update if Twitch changes the fields of that API, or if it requires an integrity check
  (Client-Integrity) without an account.
- Without a Twitch account: there is no signing in, the channels you follow are only kept on the
  box, and those of a Twitch account cannot be imported. Videos for subscribers only and those
  blocked in the box's country don't play (the app says so).
- Lists have an end (24 popular streams, 48 per category, 40 videos per channel): Twitch refuses to
  give more without an integrity check.
- Some videos have no chapters or preview pictures: Twitch doesn't provide them for all of them.
- The playback token shows up in the address displayed by the player's Info panel. It is public and
  only lasts a few minutes.

**What has not been tried**

- A real box (TV, remote control, hardware decoding other than the VM's).
- A session of several hours on the same stream.
- An aarch64 box: the package builds, it has never run.

## The app within Matte

It is a sandboxed app (Matte's decisions 0035 to 0040), like
[Jellyfin](https://github.com/DimMarr/matte-jellyfin): a container of its own, with only the
network (`"permissions": ["network"]`), its `/data` folder, where it keeps the channels you follow,
the quality, the language and the positions of the videos, and its `/cache` folder for the preview
pictures and those of Matte's home screen. Its interface is in Slint, drawn with Matte's design
system by the software renderer into the shell's buffers (`src/platform.rs`, taken from Jellyfin).

## Building it

```sh
cargo test
cargo test -- --ignored --nocapture   # against the real Twitch: every request, the tokens, the qualities
cargo run -- --headless --page home --shot shots/home.png   # screenshots, without a box
```

`--page` can be `home`, `home-empty`, `home-failed`, `live`, `games`, `game`, `search`,
`search-empty`, `channel`, `channel-offline`, `channel-long` (a very long title and description),
`channel-missing`, `resume`, `failed` or `starting`; `--keys down,right` presses those buttons
first. The screenshots are in English, or in French with `MATTE_LANGUAGE=fr`. The App Store shows
four of those in `docs/screenshots/en`.

Every text is written in both languages where it is used, `tr("Search", "Rechercher")` in Rust
(`src/lang.rs`) and `Lang.tr(...)` in `ui/main.slint`: there is no separate translation file.

For the box, statically linked (see `docs/apps/oci-publishing.md` in Matte):

```sh
tools/payload.sh x86_64   # or aarch64: payload-<arch>.tar.zst and manifest-<arch>.json
```

The CI (`.github/workflows/ci.yml`) checks the formatting, Clippy and the tests, takes the
screenshots, builds this package for both architectures, then rehearses a complete release: upload,
signature and check by Matte's own tool, on a registry and with a key that disappear with it.

## Publishing it

For each version: the same number in `Cargo.toml`, `manifest.json` and `CHANGELOG.md`, and a tag:

```sh
git tag v0.1.0
git push origin v0.1.0
```

`.github/workflows/release.yml` then builds both packages, pushes them signed to
`ghcr.io/plinv/matte-twitch` and creates the GitHub release. It stops before publishing if the key
is not the one in `matte-repo.toml`, which boxes would refuse.

The signing key was created once with [cosign](https://github.com/sigstore/cosign)
(`cosign generate-key-pair`). Its public half is in `keys`, in `matte-repo.toml`;
`cosign.key` and its password are in the repository's `COSIGN_PRIVATE_KEY` and `COSIGN_PASSWORD`
secrets, and never go into git. To change it: add the new one to `keys`, replace the secrets, then
mark the old one `revoked = true` if it has leaked.

## License

GPL-3.0-or-later, like Matte. Twitch is a trademark of Twitch Interactive, Inc.; this app is
neither made nor endorsed by Twitch.
