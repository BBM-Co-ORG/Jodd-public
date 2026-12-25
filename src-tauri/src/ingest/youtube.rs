//! Video → transcript (spec "ingest/youtube.rs"), through InnerTube's
//! `youtubei/v1/player` as the IOS client — the route the 2026-09-15 spike
//! measured working in plain HTTP, with correctly spaced Thai. UNOFFICIAL:
//! the owner accepted that risk in the spec; `examples/ingest_probe.rs` is how
//! a breakage is diagnosed.

use serde_json::Value;

// ── InnerTube client constants ────────────────────────────────────────────
// Every value YouTube sees about "which app is asking" lives HERE and nowhere
// else. Measured 2026-09-15 (spec "Spike"). YouTube retires mobile
// `clientVersion`s over time: when transcripts stop arriving, re-run the
// probe, then change this block — not a call site.
pub struct InnerTubeClient {
    pub name: &'static str,
    /// `X-Youtube-Client-Name`.
    pub name_id: &'static str,
    pub version: &'static str,
    pub device_make: &'static str,
    pub device_model: &'static str,
    pub os_name: &'static str,
    pub os_version: &'static str,
    pub user_agent: &'static str,
}

pub const IOS: InnerTubeClient = InnerTubeClient {
    name: "IOS",
    name_id: "5",
    version: "20.10.4",
    device_make: "Apple",
    device_model: "iPhone16,2",
    os_name: "iPhone",
    os_version: "18.3.2.22D82",
    user_agent: "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)",
};
// ───────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Playability {
    Ok,
    /// Spec error table: `Partial`, with a loud log naming the client version.
    LoginRequired(String),
    /// Private, removed, region-blocked…: `Failed(YouTube's reason)`.
    Unplayable(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptionTrack {
    pub base_url: String,
    pub language_code: String,
    pub is_asr: bool,
    /// The track YouTube pairs with the video's own audio — set only on
    /// auto-dubbed videos, which are the ones that list `audioTracks`.
    pub is_original: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerInfo {
    pub playability: Playability,
    pub title: Option<String>,
    pub description: Option<String>,
    pub author: Option<String>,
    /// `videoDetails.lengthSeconds`; `None` for a live stream (YouTube says 0).
    pub length_seconds: Option<u64>,
    /// `YYYY-MM-DD` from `microformat`, which the WEB player response carries
    /// and the IOS one may not — absent is normal, never an error.
    pub published: Option<String>,
    /// `videoDetails.viewCount` — the player response's only popularity
    /// figure; likes come from the Data API (`VideoStats`).
    pub views: Option<u64>,
    pub tracks: Vec<CaptionTrack>,
}

/// What the Data API says about a video's reach and engagement — read only
/// when the user saved a YouTube API key (the one comments use).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VideoStats {
    pub views: Option<u64>,
    /// Absent when the creator hides the count.
    pub likes: Option<u64>,
    /// Absent when comments are off.
    pub comments: Option<u64>,
    /// The channel's; absent when it hides them.
    pub subscribers: Option<u64>,
    /// `YYYY-MM-DD`.
    pub published: Option<String>,
}

fn nonempty(s: Option<&str>) -> Option<String> {
    s.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// Index into `captionTracks` of the track for the video's own audio. An
/// auto-dubbed video lists an ASR track per dub, the original's not first
/// (`J9NQTYUP6k0`, 2026-10-18: Bangla first, English audio). Its
/// `defaultAudioTrackIndex` names the original audio, whose
/// `captionTrackIndices` lead with its own track; `defaultCaptionTrackIndex`
/// wins when present (it was absent there).
fn original_track_index(renderer: &Value) -> Option<usize> {
    let audio = &renderer["audioTracks"][renderer["defaultAudioTrackIndex"].as_u64()? as usize];
    audio["defaultCaptionTrackIndex"].as_u64().or_else(|| audio["captionTrackIndices"][0].as_u64()).map(|i| i as usize)
}

fn player_info(v: &Value) -> PlayerInfo {
    let status = v["playabilityStatus"]["status"].as_str().unwrap_or("");
    let reason = nonempty(v["playabilityStatus"]["reason"].as_str())
        .unwrap_or_else(|| if status.is_empty() { "YouTube did not say why".to_string() } else { status.to_string() });
    let playability = match status {
        "OK" => Playability::Ok,
        "LOGIN_REQUIRED" => Playability::LoginRequired(reason),
        _ => Playability::Unplayable(reason),
    };
    let renderer = &v["captions"]["playerCaptionsTracklistRenderer"];
    let original = original_track_index(renderer);
    let tracks = renderer["captionTracks"]
        .as_array()
        .map(|a| {
            a.iter()
                .enumerate()
                .filter_map(|(i, t)| {
                    Some(CaptionTrack {
                        base_url: t["baseUrl"].as_str()?.to_string(),
                        language_code: t["languageCode"].as_str().unwrap_or("").to_string(),
                        is_asr: t["kind"].as_str() == Some("asr"),
                        is_original: original == Some(i),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    PlayerInfo {
        playability,
        title: nonempty(v["videoDetails"]["title"].as_str()),
        description: nonempty(v["videoDetails"]["shortDescription"].as_str()),
        author: nonempty(v["videoDetails"]["author"].as_str()),
        length_seconds: length_seconds(&v["videoDetails"]["lengthSeconds"]),
        published: published_date(&v["microformat"]["playerMicroformatRenderer"]),
        views: v["videoDetails"]["viewCount"].as_str().and_then(|s| s.trim().parse().ok()).or_else(|| v["videoDetails"]["viewCount"].as_u64()),
        tracks,
    }
}

/// YouTube sends `lengthSeconds` as a string ("754"); take a number too.
fn length_seconds(v: &Value) -> Option<u64> {
    v.as_str().and_then(|s| s.trim().parse().ok()).or_else(|| v.as_u64()).filter(|&n| n > 0)
}

/// `publishDate` (or `uploadDate`), cut to its `YYYY-MM-DD` — YouTube has sent
/// both a bare date and a full timestamp there.
fn published_date(renderer: &Value) -> Option<String> {
    let raw = renderer["publishDate"].as_str().or_else(|| renderer["uploadDate"].as_str())?.trim();
    let date = raw.get(..10)?;
    let b = date.as_bytes();
    let shaped = b.len() == 10 && b[4] == b'-' && b[7] == b'-' && date.chars().filter(|c| c.is_ascii_digit()).count() == 8;
    shaped.then(|| date.to_string())
}

pub fn parse_player(json: &str) -> Result<PlayerInfo, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("unreadable player response: {e}"))?;
    Ok(player_info(&v))
}

/// Title and description only — the WEB caption URLs need a PO token and
/// answer 0 bytes (spike). A streaming deserializer reads the first JSON
/// value and ignores the script text after it.
pub fn parse_watch_page(html: &str) -> Option<PlayerInfo> {
    let at = html.find("ytInitialPlayerResponse")?;
    let rest = html[at + "ytInitialPlayerResponse".len()..].trim_start().strip_prefix('=')?.trim_start();
    let v: Value = serde_json::Deserializer::from_str(rest).into_iter::<Value>().next()?.ok()?;
    Some(player_info(&v))
}

/// On a dubbed video, the original audio's language decides: a manual track
/// in it, else its own track — never a dub's. Otherwise manual over ASR.
pub fn choose_track(tracks: &[CaptionTrack]) -> Option<&CaptionTrack> {
    if let Some(original) = tracks.iter().find(|t| t.is_original) {
        let lang = |t: &CaptionTrack| t.language_code.split('-').next().unwrap_or("").to_ascii_lowercase();
        return tracks.iter().find(|t| !t.is_asr && lang(t) == lang(original)).or(Some(original));
    }
    tracks.iter().find(|t| !t.is_asr).or_else(|| tracks.first())
}

/// Tags → spaces, then entities decoded TWICE (the IOS payload carries
/// `&amp;#39;`), then whitespace collapsed.
pub fn caption_text(body: &str) -> String {
    let mut stripped = String::with_capacity(body.len());
    let mut in_tag = false;
    for c in body.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                stripped.push(' ');
            }
            _ if !in_tag => stripped.push(c),
            _ => {}
        }
    }
    let once = crate::db::decode_html_entities(&stripped).into_owned();
    let twice = crate::db::decode_html_entities(&once).into_owned();
    twice.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Spaces between two Thai characters, per Thai character. Caption-segment
/// joins give a few percent; one space per word (the ANDROID client's output)
/// gives ~20%. Printed by the probe, asserted by the Thai fixture test.
pub fn thai_word_gap_ratio(text: &str) -> f64 {
    let is_thai = |c: char| ('\u{0E00}'..='\u{0E7F}').contains(&c);
    let chars: Vec<char> = text.chars().collect();
    let thai = chars.iter().filter(|c| is_thai(**c)).count();
    if thai == 0 {
        return 0.0;
    }
    let gaps = chars.windows(3).filter(|w| is_thai(w[0]) && w[1] == ' ' && is_thai(w[2])).count();
    gaps as f64 / thai as f64
}

/// The writing system a letter belongs to, by Unicode block. Han and kana
/// share one entry: a Japanese title mixes them, and so do its captions.
fn script_of(c: char) -> Option<&'static str> {
    Some(match c as u32 {
        0x0E00..=0x0E7F => "Thai",
        0x0E80..=0x0EFF => "Lao",
        0x1780..=0x17FF => "Khmer",
        0x1000..=0x109F => "Burmese",
        0x0900..=0x097F => "Devanagari",
        0x0600..=0x06FF => "Arabic",
        0x0590..=0x05FF => "Hebrew",
        0x0400..=0x04FF => "Cyrillic",
        0x0370..=0x03FF => "Greek",
        0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => "Korean",
        0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF => "Chinese/Japanese",
        _ if c.is_alphabetic() && (c as u32) < 0x0250 => "Latin",
        _ => return None,
    })
}

/// The script a non-Latin title is mostly in, when an auto-caption transcript
/// carries almost none of it (under 5% of its letters) — YouTube ran speech
/// recognition in the wrong language. `mVjLpG6-OwQ` (2026-11-04): Thai
/// dialogue, the uploader's audio language `en`, captions English nonsense.
/// A Latin or mixed title never flags: a Thai-titled English lesson is real.
pub fn mistranscribed_script(title: &str, transcript: &str) -> Option<&'static str> {
    let count = |text: &str| {
        let mut n: Vec<(&'static str, usize)> = Vec::new();
        for s in text.chars().filter_map(script_of) {
            match n.iter_mut().find(|(k, _)| *k == s) {
                Some((_, c)) => *c += 1,
                None => n.push((s, 1)),
            }
        }
        n
    };
    let in_title = count(title);
    let total: usize = in_title.iter().map(|(_, c)| c).sum();
    let &(script, _) = in_title.iter().find(|(s, n)| *s != "Latin" && *n >= 4 && n * 2 > total)?;
    let in_text = count(transcript);
    let letters: usize = in_text.iter().map(|(_, c)| c).sum();
    let same = in_text.iter().find(|(s, _)| *s == script).map_or(0, |(_, c)| *c);
    (letters > 0 && same * 20 < letters).then_some(script)
}

use reqwest::Method;
use tokio_util::sync::CancellationToken;

use crate::ingest::net::{read_capped, send_guarded, GuardedRequest, CANCELLED};
use crate::ingest::web::{decode, MAX_BODY_BYTES};
use crate::ingest::{FetchPolicy, FetchStatus, FetchedSource, SourceKind};

/// Injectable so tests can point every request at mockito.
#[derive(Debug, Clone)]
pub struct YoutubeEndpoints {
    pub player_url: String,
    pub watch_url_prefix: String,
}

impl Default for YoutubeEndpoints {
    fn default() -> Self {
        YoutubeEndpoints {
            player_url: "https://www.youtube.com/youtubei/v1/player?prettyPrint=false".into(),
            watch_url_prefix: "https://www.youtube.com/watch?v=".into(),
        }
    }
}

async fn get_body(req: GuardedRequest, policy: FetchPolicy, cancel: &CancellationToken) -> Result<String, String> {
    let resp = send_guarded(req, policy, cancel).await?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }
    // Finding F5: `decode(_, None)` sniffs a `charset=` string out of the
    // first 4 KB of the BODY when no content-type is given — a fine fallback
    // for a real HTML page, but every response `get_body` reads here (the IOS
    // player's JSON, the watch-page HTML, the caption XML) is YouTube's own
    // UTF-8 output, and a video description or caption can itself contain the
    // literal text "charset=" and mis-select an encoding. State it explicitly
    // instead of sniffing.
    Ok(decode(&read_capped(resp, MAX_BODY_BYTES, cancel).await?, Some("application/json; charset=utf-8")))
}

pub async fn request_player(id: &str, endpoints: &YoutubeEndpoints, policy: FetchPolicy, cancel: &CancellationToken) -> Result<PlayerInfo, String> {
    let body = serde_json::json!({
        "context": {"client": {
            "clientName": IOS.name, "clientVersion": IOS.version, "deviceMake": IOS.device_make,
            "deviceModel": IOS.device_model, "osName": IOS.os_name, "osVersion": IOS.os_version,
            "hl": "en", "gl": "US"
        }},
        "videoId": id, "contentCheckOk": true, "racyCheckOk": true
    });
    let req = GuardedRequest {
        method: Method::POST,
        url: endpoints.player_url.clone(),
        headers: vec![
            ("content-type", "application/json".into()),
            ("user-agent", IOS.user_agent.into()),
            ("x-youtube-client-name", IOS.name_id.into()),
            ("x-youtube-client-version", IOS.version.into()),
        ],
        body: Some(body.to_string().into_bytes()),
        cookies: Vec::new(),
    };
    parse_player(&get_body(req, policy, cancel).await?)
}

fn warn_possibly_stale(what: &str) {
    crate::log!(
        "ingest: YouTube returned {what} to the IOS client (clientVersion {}) — the client constants may be stale; run `cargo run --example ingest_probe`",
        IOS.version
    );
}

/// The section a YouTube source's text opens with: who made the video, when,
/// how long it is, and how popular it is.
pub const DETAILS_HEADER: &str = "--- Video details ---";
/// The section holding the uploader's description.
pub const DESCRIPTION_HEADER: &str = "--- Description ---";
/// The line that ends the sections above and opens the transcript.
pub const TRANSCRIPT_HEADER: &str = "--- Transcript ---";

/// `15533` → `15,533`.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Likes as a share of views, the plainest engagement figure: one decimal,
/// two below 0.1 %. `None` without both counts.
fn like_rate(likes: Option<u64>, views: Option<u64>) -> Option<String> {
    let (likes, views) = (likes?, views.filter(|&v| v > 0)?);
    let pct = likes as f64 * 100.0 / views as f64;
    Some(if pct < 0.1 { format!("{pct:.2}%") } else { format!("{pct:.1}%") })
}

/// The details lines, one fact per line, only what YouTube actually said.
/// The Data API's counts win over the player's (same moment, but the API is
/// the documented source); a missing figure is a missing line.
pub fn details_lines(info: &PlayerInfo, stats: Option<&VideoStats>) -> Vec<String> {
    let mut out = Vec::new();
    let subscribers = stats.and_then(|s| s.subscribers);
    match (info.author.as_deref(), subscribers) {
        (Some(a), Some(n)) => out.push(format!("Channel: {} ({} subscribers)", a.trim(), grouped(n))),
        (Some(a), None) => out.push(format!("Channel: {}", a.trim())),
        (None, Some(n)) => out.push(format!("Channel subscribers: {}", grouped(n))),
        (None, None) => {}
    }
    if let Some(p) = stats.and_then(|s| s.published.clone()).or_else(|| info.published.clone()) {
        out.push(format!("Published: {p}"));
    }
    if let Some(d) = info.length_seconds {
        out.push(format!("Length: {}", crate::tv_now::clock(d)));
    }
    let views = stats.and_then(|s| s.views).or(info.views);
    if let Some(v) = views {
        out.push(format!("Views: {}", grouped(v)));
    }
    let likes = stats.and_then(|s| s.likes);
    if let Some(l) = likes {
        match like_rate(likes, views) {
            Some(r) => out.push(format!("Likes: {} ({r} of views)", grouped(l))),
            None => out.push(format!("Likes: {}", grouped(l))),
        }
    }
    if let Some(c) = stats.and_then(|s| s.comments) {
        out.push(format!("Comments: {}", grouped(c)));
    }
    out
}

/// The details and description sections, each with its header; empty when
/// YouTube said nothing of either.
fn sections(info: &PlayerInfo, stats: Option<&VideoStats>) -> Vec<String> {
    let mut out = Vec::new();
    let details = details_lines(info, stats);
    if !details.is_empty() {
        out.push(format!("{DETAILS_HEADER}\n{}", details.join("\n")));
    }
    if let Some(d) = info.description.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        out.push(format!("{DESCRIPTION_HEADER}\n{d}"));
    }
    out
}

/// A YouTube source's text when its transcript was read: the video's details
/// (channel, length, views, likes…), the uploader's description, then the
/// transcript. Before 2026-11-24 the transcript was all there was — the
/// creator's own summary, its links and every sign of how popular the video
/// is never reached the note. The sections go FIRST so the AI cap
/// (`MAP_INPUT_CHARS`) and the source-note cap never cut them from a long
/// talk. With nothing to say above it, the transcript alone, as before.
pub fn text_with_transcript(info: &PlayerInfo, stats: Option<&VideoStats>, transcript: &str) -> String {
    let mut parts = sections(info, stats);
    if parts.is_empty() {
        return transcript.to_string();
    }
    parts.push(format!("{TRANSCRIPT_HEADER}\n{transcript}"));
    parts.join("\n\n")
}

/// A playable video YouTube said nothing about but `description` — for
/// tests elsewhere that need a YouTube source's text.
#[cfg(test)]
pub(crate) fn described(description: Option<&str>) -> PlayerInfo {
    PlayerInfo {
        playability: Playability::Ok,
        title: None,
        description: description.map(str::to_string),
        author: None,
        length_seconds: None,
        published: None,
        views: None,
        tracks: Vec::new(),
    }
}

/// Whether `text` opens with the sections `text_with_transcript` writes — a
/// copy saved before them does not.
pub fn has_sections(text: &str) -> bool {
    text.starts_with(&format!("{DETAILS_HEADER}\n")) || text.starts_with(&format!("{DESCRIPTION_HEADER}\n"))
}

/// What was said in a YouTube source: the transcript below its sections,
/// without comments or pasted text. Text with no sections (an older copy, a
/// `Partial` title + description) is returned as `without_discussion` leaves
/// it. The LAST transcript header is the real one — `caption_text` is a
/// single line, so once the comments are cut, a header the description
/// itself contains comes before it.
pub fn spoken_text(text: &str) -> &str {
    let text = super::discuss::without_discussion(text);
    if !has_sections(text) {
        return text;
    }
    let marker = format!("\n\n{TRANSCRIPT_HEADER}\n");
    text.rfind(&marker).map_or("", |i| text[i + marker.len()..].trim())
}

/// No transcript: the title, the video's details and its description — what
/// is known about the video, so Transcript mode still has it to write.
fn partial(url: &str, info: &PlayerInfo, stats: Option<&VideoStats>, reason: &str) -> FetchedSource {
    let details = details_lines(info, stats).join("\n");
    let text = [info.title.as_deref(), Some(details.as_str()).filter(|d| !d.is_empty()), info.description.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n\n");
    if text.is_empty() {
        return FetchedSource { title: info.title.clone(), ..FetchedSource::failed(url, SourceKind::YouTube, reason) };
    }
    FetchedSource { url: url.to_string(), kind: SourceKind::YouTube, title: info.title.clone(), text, status: FetchStatus::Partial(reason.to_string()) }
}

async fn watch_fallback(
    url: &str,
    id: &str,
    endpoints: &YoutubeEndpoints,
    stats: Option<&VideoStats>,
    policy: FetchPolicy,
    cancel: &CancellationToken,
    reason: &str,
) -> FetchedSource {
    let req = GuardedRequest {
        headers: vec![("accept-language", "en-US,en;q=0.9".into())],
        ..GuardedRequest::get(&format!("{}{id}", endpoints.watch_url_prefix))
    };
    match get_body(req, policy, cancel).await.and_then(|html| parse_watch_page(&html).ok_or_else(|| "no player data on the watch page".into())) {
        Ok(info) => partial(url, &info, stats, reason),
        Err(e) => FetchedSource::failed(url, SourceKind::YouTube, format!("{reason}; the watch page also failed ({e})")),
    }
}

/// Spec Decision 2 and the error table: never fails the ingest; degrades to
/// `Partial` (title + details + description) or `Failed(reason)`. `stats`:
/// the Data API's counts, when the user saved a key.
pub async fn fetch_youtube(
    url: &str,
    id: &str,
    endpoints: &YoutubeEndpoints,
    stats: Option<&VideoStats>,
    policy: FetchPolicy,
    cancel: &CancellationToken,
) -> FetchedSource {
    let player = match request_player(id, endpoints, policy, cancel).await {
        Ok(p) => p,
        Err(e) if e == CANCELLED => return FetchedSource::failed(url, SourceKind::YouTube, CANCELLED),
        Err(e) => return watch_fallback(url, id, endpoints, stats, policy, cancel, &format!("the player request failed ({e})")).await,
    };
    match &player.playability {
        Playability::Unplayable(reason) => {
            return FetchedSource { title: player.title.clone(), ..FetchedSource::failed(url, SourceKind::YouTube, reason.clone()) }
        }
        Playability::LoginRequired(reason) => {
            warn_possibly_stale(&format!("LOGIN_REQUIRED ({reason})"));
            return watch_fallback(url, id, endpoints, stats, policy, cancel, &format!("YouTube asked to sign in ({reason})")).await;
        }
        Playability::Ok => {}
    }
    let Some(track) = choose_track(&player.tracks) else {
        return partial(url, &player, stats, "no captions");
    };
    let caption_req = GuardedRequest { headers: vec![("user-agent", IOS.user_agent.into())], ..GuardedRequest::get(&track.base_url) };
    let body = match get_body(caption_req, policy, cancel).await {
        Ok(b) => b,
        Err(e) => return partial(url, &player, stats, &format!("the transcript request failed ({e})")),
    };
    let text = caption_text(&body);
    if text.is_empty() {
        warn_possibly_stale("an empty caption body");
        return partial(url, &player, stats, "YouTube returned an empty transcript");
    }
    // A manual track was written by a person (a translation is fine); only
    // YouTube's own speech recognition can be run in the wrong language.
    if track.is_asr {
        if let Some(script) = mistranscribed_script(player.title.as_deref().unwrap_or(""), &text) {
            let reason = format!(
                "YouTube's automatic captions are in \"{}\" but the title is in {script} — they look mistranscribed, so only the title and description were used",
                track.language_code
            );
            return partial(url, &player, stats, &reason);
        }
    }
    let text = text_with_transcript(&player, stats, &text);
    FetchedSource { url: url.to_string(), kind: SourceKind::YouTube, title: player.title.clone(), text, status: FetchStatus::Ok }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN: &str = include_str!("fixtures/yt_player_ios_en.json");
    const TH: &str = include_str!("fixtures/yt_player_ios_th.json");
    const GONE: &str = include_str!("fixtures/yt_player_ios_unavailable.json");
    const DUBBED: &str = include_str!("fixtures/yt_player_ios_dubbed.json");
    const CAPTION_EN: &str = include_str!("fixtures/yt_caption_en.xml");
    const CAPTION_TH: &str = include_str!("fixtures/yt_caption_th.xml");
    const WATCH_EN: &str = include_str!("fixtures/yt_watch_en.html");

    #[test]
    fn the_english_capture_is_playable_with_captions() {
        let info = parse_player(EN).unwrap();
        assert_eq!(info.playability, Playability::Ok);
        assert!(info.title.as_deref().is_some_and(|t| !t.is_empty()));
        assert!(info.tracks.iter().any(|t| t.language_code.starts_with("en")), "{:?}", info.tracks);
    }

    #[test]
    fn the_player_response_names_the_channel() {
        let info = parse_player(r#"{"playabilityStatus":{"status":"OK"},"videoDetails":{"title":"T","author":" Some Channel "}}"#).unwrap();
        assert_eq!((info.length_seconds, info.published.as_deref()), (None, None), "absent is not an error");
        assert_eq!(info.author.as_deref(), Some("Some Channel"));
        assert_eq!(parse_player(EN).unwrap().author, None, "the trimmed fixtures carry none");
    }

    #[test]
    fn length_and_publish_date_are_read_when_sent() {
        let info = parse_player(
            r#"{"playabilityStatus":{"status":"OK"},"videoDetails":{"lengthSeconds":"754"},
                "microformat":{"playerMicroformatRenderer":{"publishDate":"2026-03-04T07:00:00-08:00"}}}"#,
        )
        .unwrap();
        assert_eq!((info.length_seconds, info.published.as_deref()), (Some(754), Some("2026-03-04")));
        let live = parse_player(r#"{"videoDetails":{"lengthSeconds":"0"},"microformat":{"playerMicroformatRenderer":{"uploadDate":"2026-03-04"}}}"#).unwrap();
        assert_eq!((live.length_seconds, live.published.as_deref()), (None, Some("2026-03-04")), "0 is a live stream; uploadDate is the fallback");
        let odd = parse_player(r#"{"videoDetails":{"lengthSeconds":12},"microformat":{"playerMicroformatRenderer":{"publishDate":"March 4"}}}"#).unwrap();
        assert_eq!((odd.length_seconds, odd.published), (Some(12), None), "a number is taken; a date that is not YYYY-MM-DD is not");
    }

    #[test]
    fn the_thai_capture_has_only_auto_captions() {
        let info = parse_player(TH).unwrap();
        assert!(choose_track(&info.tracks).expect("a track").is_asr);
    }

    #[test]
    fn a_non_ok_playability_carries_youtubes_reason() {
        match parse_player(GONE).unwrap().playability {
            Playability::Unplayable(reason) => assert!(!reason.is_empty()),
            other => panic!("expected Unplayable, got {other:?}"),
        }
    }

    /// `J9NQTYUP6k0` (2026-10-18): auto-dubbed into 20 languages, every
    /// caption track ASR, Bangla listed first. Its own audio is English.
    #[test]
    fn a_dubbed_video_uses_the_captions_of_its_original_audio() {
        let info = parse_player(DUBBED).unwrap();
        assert_eq!(info.tracks.first().map(|t| t.language_code.as_str()), Some("bn"), "the capture must list a dub first, or this pins nothing");
        assert_eq!(choose_track(&info.tracks).map(|t| t.language_code.as_str()), Some("en"));
    }

    /// Derived from the capture's own track shape: YouTube did not hand us a
    /// video with both kinds.
    #[test]
    fn a_manual_track_is_preferred_over_asr() {
        let asr = CaptionTrack { base_url: "a".into(), language_code: "en".into(), is_asr: true, is_original: false };
        let manual = CaptionTrack { base_url: "m".into(), language_code: "en".into(), is_asr: false, is_original: false };
        assert_eq!(choose_track(&[asr.clone(), manual.clone()]), Some(&manual));
        assert_eq!(choose_track(&[asr.clone()]), Some(&asr));
        assert_eq!(choose_track(&[]), None);
    }

    /// Derived: YouTube did not hand us a dubbed video with manual tracks.
    /// A manual track in the original's language beats its ASR; a manual
    /// track in a dub's language does not.
    #[test]
    fn on_a_dubbed_video_only_a_manual_track_in_the_original_language_wins() {
        let track = |code: &str, is_asr: bool, is_original: bool| CaptionTrack { base_url: code.into(), language_code: code.into(), is_asr, is_original };
        let (dub_manual, original, original_manual) = (track("fr", false, false), track("en", true, true), track("en-GB", false, false));
        assert_eq!(choose_track(&[dub_manual.clone(), original.clone()]), Some(&original));
        assert_eq!(choose_track(&[dub_manual, original, original_manual.clone()]), Some(&original_manual));
    }

    #[test]
    fn caption_text_strips_tags_and_decodes_entities_twice() {
        assert_eq!(caption_text(r#"<timedtext><body><p t="0">it&amp;#39;s</p><p t="1">A &amp;amp; B</p></body></timedtext>"#), "it's A & B");
        let en = caption_text(CAPTION_EN);
        assert!(!en.is_empty());
        assert!(!en.contains('<') && !en.contains("&#39;") && !en.contains("&amp;"), "{en}");
    }

    #[test]
    fn caption_text_keeps_a_literal_greater_than_in_the_text() {
        assert_eq!(caption_text(r#"<transcript><text start="0">5 > 3</text></transcript>"#), "5 > 3");
    }

    /// The spike's reason for choosing IOS: ANDROID spaced every Thai word.
    /// The control proves the metric can see that failure.
    #[test]
    fn the_thai_transcript_reads_as_normal_thai() {
        let th = caption_text(CAPTION_TH);
        assert!(th.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c)), "no Thai in the capture: {th}");
        assert!(thai_word_gap_ratio(&th) < 0.08, "ratio {} — per-word spacing: {th}", thai_word_gap_ratio(&th));
        assert!(thai_word_gap_ratio("ยก ตัว อย่าง เช่น การ ทำ งาน") > 0.08, "control: the metric must see per-word spacing");
    }

    /// `mVjLpG6-OwQ` (2026-11-04, a Viu highlight): Thai dialogue, one ASR
    /// track, `en` — YouTube ran English recognition on Thai speech.
    const VIU_TITLE: &str = "[Highlight] งานคืนละหนึ่งหมื่น สนใจไหม? | The Rules กฎหลังเที่ยงคืน EP.1 | รับชมได้ทาง Viu เท่านั้น";
    const VIU_GARBLE: &str = "Cooler. Missed it by a lot. Cup. Cajun cooler than me. I don't know what kind of cup. I don't know what kind of cup.";

    #[test]
    fn captions_in_another_script_than_the_title_are_flagged() {
        assert_eq!(mistranscribed_script(VIU_TITLE, VIU_GARBLE), Some("Thai"));
        assert_eq!(mistranscribed_script("내 하루 브이로그 서울", "I don't know what kind of cup"), Some("Korean"));
    }

    #[test]
    fn captions_in_the_titles_script_are_not_flagged() {
        let th = parse_player(TH).unwrap();
        assert_eq!(mistranscribed_script(th.title.as_deref().unwrap(), &caption_text(CAPTION_TH)), None, "real Thai ASR");
        let en = parse_player(EN).unwrap();
        assert_eq!(mistranscribed_script(en.title.as_deref().unwrap(), &caption_text(CAPTION_EN)), None, "real English ASR");
        assert_eq!(mistranscribed_script("東京の一日 vlog", "今日は東京に行きました"), None, "kanji title, kana captions");
    }

    #[test]
    fn a_latin_or_mixed_title_never_flags() {
        assert_eq!(mistranscribed_script("Learn English with ครูเอ", "Today we learn the past tense"), None, "Latin is the majority");
        assert_eq!(mistranscribed_script("EP.1 ก", "hello there"), None, "too little non-Latin to judge");
        assert_eq!(mistranscribed_script(VIU_TITLE, "12:30 — 99 %"), None, "no letters in the captions to judge");
    }

    #[test]
    fn the_watch_page_yields_the_same_title() {
        let page = parse_watch_page(WATCH_EN).expect("player response on the page");
        assert_eq!(page.title, parse_player(EN).unwrap().title);
        assert!(parse_watch_page("<html>consent wall</html>").is_none());
    }

    #[test]
    fn the_client_block_matches_the_spike() {
        assert_eq!((IOS.name, IOS.name_id, IOS.version), ("IOS", "5", "20.10.4"));
        assert!(IOS.user_agent.starts_with("com.google.ios.youtube/20.10.4 "));
    }

    use crate::ingest::FetchStatus;
    use mockito::Matcher;
    use tokio_util::sync::CancellationToken;

    const VIDEO: &str = "https://www.youtube.com/watch?v=jXtnhyro-QE";

    fn endpoints(server: &mockito::ServerGuard) -> YoutubeEndpoints {
        YoutubeEndpoints {
            player_url: format!("{}/youtubei/v1/player?prettyPrint=false", server.url()),
            watch_url_prefix: format!("{}/watch?v=", server.url()),
        }
    }

    /// The fixtures' redacted `baseUrl` points at youtube.com; aim it at mockito.
    fn local(json: &str, server: &mockito::ServerGuard) -> String {
        json.replace("https://www.youtube.com/api/timedtext", &format!("{}/api/timedtext", server.url()))
    }

    async fn run(server: &mockito::ServerGuard) -> crate::ingest::FetchedSource {
        fetch_youtube(VIDEO, "jXtnhyro-QE", &endpoints(server), None, FetchPolicy { allow_loopback: true }, &CancellationToken::new()).await
    }

    #[tokio::test]
    async fn a_playable_video_with_captions_is_ok_and_asks_as_the_ios_client() {
        let mut server = mockito::Server::new_async().await;
        let player = server
            .mock("POST", "/youtubei/v1/player")
            .match_query(Matcher::Any)
            .match_header("x-youtube-client-name", "5")
            .match_header("x-youtube-client-version", "20.10.4")
            .match_header("user-agent", IOS.user_agent)
            .match_body(Matcher::PartialJson(serde_json::json!({
                "context": {"client": {"clientName": "IOS", "clientVersion": "20.10.4", "deviceModel": "iPhone16,2", "osVersion": "18.3.2.22D82"}},
                "videoId": "jXtnhyro-QE"
            })))
            .with_status(200)
            .with_body(local(EN, &server))
            .create_async()
            .await;
        let _c = server.mock("GET", "/api/timedtext").match_query(Matcher::Any).with_status(200).with_body(CAPTION_EN).create_async().await;
        let s = run(&server).await;
        player.assert_async().await;
        assert_eq!(s.status, FetchStatus::Ok);
        assert_eq!(s.title, parse_player(EN).unwrap().title);
        let info = parse_player(&local(EN, &server)).unwrap();
        assert!(info.description.is_some(), "the capture carries a description");
        assert_eq!(s.text, text_with_transcript(&info, None, &caption_text(CAPTION_EN)));
        assert_eq!(spoken_text(&s.text), caption_text(CAPTION_EN));
    }

    /// 2026-11-24: a video shared with captions lost its description — the
    /// creator's summary and its links were in neither the note nor its
    /// source — and nothing said how popular the video is.
    #[tokio::test]
    async fn details_and_description_ride_along_with_the_transcript() {
        let mut server = mockito::Server::new_async().await;
        let mut v: serde_json::Value = serde_json::from_str(&local(EN, &server)).unwrap();
        let description = "Tired of generic AI faces?\n\n• Step 1 (Full-Body Anchor)\n\nresource\nhttps://github.com/amao2001/ganl";
        v["videoDetails"]["shortDescription"] = serde_json::Value::String(description.into());
        v["videoDetails"]["author"] = serde_json::json!("Veteran AI");
        v["videoDetails"]["lengthSeconds"] = serde_json::json!("701");
        v["videoDetails"]["viewCount"] = serde_json::json!("15533");
        let _p = server.mock("POST", "/youtubei/v1/player").match_query(Matcher::Any).with_status(200).with_body(v.to_string()).create_async().await;
        let _c = server.mock("GET", "/api/timedtext").match_query(Matcher::Any).with_status(200).with_body(CAPTION_EN).create_async().await;
        let stats = VideoStats { views: Some(15_600), likes: Some(353), comments: Some(17), subscribers: Some(11_800), published: Some("2026-11-23".into()) };
        let s = fetch_youtube(VIDEO, "jXtnhyro-QE", &endpoints(&server), Some(&stats), FetchPolicy { allow_loopback: true }, &CancellationToken::new()).await;
        assert_eq!(s.status, FetchStatus::Ok);
        let expected = format!(
            "{DETAILS_HEADER}\nChannel: Veteran AI (11,800 subscribers)\nPublished: 2026-11-23\nLength: 11:41\nViews: 15,600\nLikes: 353 (2.3% of views)\nComments: 17\n\n{DESCRIPTION_HEADER}\n{description}\n\n{TRANSCRIPT_HEADER}\n{}",
            caption_text(CAPTION_EN)
        );
        assert_eq!(s.text, expected);
        assert!(has_sections(&s.text));
        assert_eq!(spoken_text(&s.text), caption_text(CAPTION_EN));
    }

    /// No API key: the player's own figures, and no likes line.
    #[test]
    fn without_the_data_api_the_players_views_are_used() {
        let info = parse_player(r#"{"playabilityStatus":{"status":"OK"},"videoDetails":{"title":"T","author":"C","viewCount":"1234567","lengthSeconds":"59"}}"#).unwrap();
        assert_eq!(details_lines(&info, None), vec!["Channel: C", "Length: 0:59", "Views: 1,234,567"]);
        let hidden = VideoStats { views: Some(2_000_000), likes: Some(1_000), ..Default::default() };
        assert_eq!(details_lines(&info, Some(&hidden))[2..], ["Views: 2,000,000".to_string(), "Likes: 1,000 (0.05% of views)".to_string()]);
    }

    #[test]
    fn nothing_known_is_the_transcript_alone() {
        assert_eq!(text_with_transcript(&described(None), None, "what was said"), "what was said");
        assert_eq!(text_with_transcript(&described(Some("  \n ")), None, "what was said"), "what was said");
        assert!(!has_sections("what was said"));
        assert_eq!(spoken_text("what was said"), "what was said");
    }

    #[test]
    fn spoken_text_is_the_transcript_whatever_the_description_says() {
        // A description that writes the transcript header itself.
        let forged = format!("Notes\n\n{TRANSCRIPT_HEADER}\nnot speech");
        let text = text_with_transcript(&described(Some(&forged)), None, "what was said");
        assert_eq!(spoken_text(&text), "what was said");
        // Comments ride after the transcript and may write the header too.
        let comments = format!("{text}\n\n{} (1 of 1 comments) ---\n@a: hi\n\n{TRANSCRIPT_HEADER}\nnot speech", crate::ingest::discuss::COMMENTS_HEADER);
        let with_paste = crate::ingest::discuss::append_pasted(&comments, "a pasted comment");
        assert_eq!(spoken_text(&with_paste), "what was said");
        // Sections with no transcript below them say nothing.
        assert_eq!(spoken_text(&format!("{DESCRIPTION_HEADER}\nonly this")), "");
    }

    /// Derived from the English capture with its captions removed.
    #[tokio::test]
    async fn no_caption_tracks_is_partial_with_title_and_description() {
        let mut v: serde_json::Value = serde_json::from_str(EN).unwrap();
        v["captions"] = serde_json::Value::Null;
        let mut server = mockito::Server::new_async().await;
        let _p = server.mock("POST", "/youtubei/v1/player").match_query(Matcher::Any).with_status(200).with_body(v.to_string()).create_async().await;
        let s = run(&server).await;
        assert_eq!(s.status, FetchStatus::Partial("no captions".into()));
        assert!(s.text.contains(parse_player(EN).unwrap().title.as_deref().unwrap()));
    }

    /// The Viu case end to end: the Thai capture with its one ASR track
    /// relabelled `en` and English nonsense as the body.
    #[tokio::test]
    async fn auto_captions_in_the_wrong_language_fall_back_to_title_and_description() {
        let mut server = mockito::Server::new_async().await;
        let mut v: serde_json::Value = serde_json::from_str(&local(TH, &server)).unwrap();
        v["captions"]["playerCaptionsTracklistRenderer"]["captionTracks"][0]["languageCode"] = serde_json::json!("en");
        let _p = server.mock("POST", "/youtubei/v1/player").match_query(Matcher::Any).with_status(200).with_body(v.to_string()).create_async().await;
        let garble = format!("<transcript><text start=\"0\">{VIU_GARBLE}</text></transcript>");
        let _c = server.mock("GET", "/api/timedtext").match_query(Matcher::Any).with_status(200).with_body(garble).create_async().await;
        let s = run(&server).await;
        let FetchStatus::Partial(reason) = &s.status else { panic!("expected Partial, got {:?}", s.status) };
        assert!(reason.contains("Thai") && reason.contains("en"), "{reason}");
        assert!(!s.text.contains("kind of cup"), "the garbled captions must not reach the note: {}", s.text);
        assert!(s.text.contains(parse_player(TH).unwrap().title.as_deref().unwrap()));
    }

    /// The control: the same capture, unaltered, is genuine Thai ASR.
    #[tokio::test]
    async fn thai_auto_captions_on_a_thai_video_stay_ok() {
        let mut server = mockito::Server::new_async().await;
        let _p = server.mock("POST", "/youtubei/v1/player").match_query(Matcher::Any).with_status(200).with_body(local(TH, &server)).create_async().await;
        let _c = server.mock("GET", "/api/timedtext").match_query(Matcher::Any).with_status(200).with_body(CAPTION_TH).create_async().await;
        let s = run(&server).await;
        assert_eq!(s.status, FetchStatus::Ok);
        assert_eq!(spoken_text(&s.text), caption_text(CAPTION_TH));
    }

    /// A person wrote a manual track — English subtitles on a Thai drama are
    /// a translation, not a mistranscription.
    #[tokio::test]
    async fn a_manual_track_in_another_language_is_trusted() {
        let mut server = mockito::Server::new_async().await;
        let mut v: serde_json::Value = serde_json::from_str(&local(TH, &server)).unwrap();
        let track = &mut v["captions"]["playerCaptionsTracklistRenderer"]["captionTracks"][0];
        track["languageCode"] = serde_json::json!("en");
        track.as_object_mut().unwrap().remove("kind");
        let _p = server.mock("POST", "/youtubei/v1/player").match_query(Matcher::Any).with_status(200).with_body(v.to_string()).create_async().await;
        let _c = server.mock("GET", "/api/timedtext").match_query(Matcher::Any).with_status(200).with_body(CAPTION_EN).create_async().await;
        assert_eq!(run(&server).await.status, FetchStatus::Ok);
    }

    #[tokio::test]
    async fn an_empty_caption_body_is_partial() {
        let mut server = mockito::Server::new_async().await;
        let _p = server.mock("POST", "/youtubei/v1/player").match_query(Matcher::Any).with_status(200).with_body(local(EN, &server)).create_async().await;
        let _c = server.mock("GET", "/api/timedtext").match_query(Matcher::Any).with_status(200).with_body("").create_async().await;
        assert_eq!(run(&server).await.status, FetchStatus::Partial("YouTube returned an empty transcript".into()));
    }

    /// Finding F5: `get_body`'s response is always YouTube's own UTF-8
    /// output, and `decode(_, None)`'s fallback sniffs a `charset=` string
    /// out of the first 4 KB of the BODY ITSELF when no content-type is
    /// given — a video description can legitimately contain that literal
    /// text (someone writing about character encodings, or just this test).
    /// Multi-byte UTF-8 (café, 日本語) decoded as a single-byte encoding like
    /// windows-1252 comes out as mojibake, which is the regression this
    /// guards: `get_body` must state UTF-8 explicitly rather than sniff.
    #[tokio::test]
    async fn a_charset_looking_string_in_the_description_does_not_change_the_decoding() {
        let mut v: serde_json::Value = serde_json::from_str(EN).unwrap();
        v["videoDetails"]["shortDescription"] = serde_json::Value::String("see charset=windows-1252 for an example".into());
        v["videoDetails"]["title"] = serde_json::Value::String("café — 日本語".into());
        v["captions"] = serde_json::Value::Null; // no caption fetch needed for this assertion
        let mut server = mockito::Server::new_async().await;
        let _p = server.mock("POST", "/youtubei/v1/player").match_query(Matcher::Any).with_status(200).with_body(v.to_string()).create_async().await;
        let s = run(&server).await;
        assert_eq!(s.title.as_deref(), Some("café — 日本語"), "{:?}", s.title);
    }

    #[tokio::test]
    async fn a_non_ok_playability_fails_with_youtubes_reason() {
        let mut server = mockito::Server::new_async().await;
        let _p = server.mock("POST", "/youtubei/v1/player").match_query(Matcher::Any).with_status(200).with_body(GONE).create_async().await;
        let Playability::Unplayable(reason) = parse_player(GONE).unwrap().playability else { unreachable!() };
        assert_eq!(run(&server).await.status, FetchStatus::Failed(reason));
    }

    /// Derived: the English capture with its status replaced by the shape the
    /// spike's research names for a bot check.
    #[tokio::test]
    async fn login_required_falls_back_to_the_watch_page_as_partial() {
        let mut v: serde_json::Value = serde_json::from_str(EN).unwrap();
        v["playabilityStatus"] = serde_json::json!({"status": "LOGIN_REQUIRED", "reason": "Sign in to confirm you're not a bot"});
        v["videoDetails"] = serde_json::Value::Null;
        let mut server = mockito::Server::new_async().await;
        let _p = server.mock("POST", "/youtubei/v1/player").match_query(Matcher::Any).with_status(200).with_body(v.to_string()).create_async().await;
        let _w = server.mock("GET", "/watch").match_query(Matcher::Any).with_status(200).with_header("content-type", "text/html").with_body(WATCH_EN).create_async().await;
        let s = run(&server).await;
        assert!(matches!(&s.status, FetchStatus::Partial(r) if r.contains("sign in")), "{:?}", s.status);
        assert_eq!(s.title, parse_player(EN).unwrap().title);
    }

    #[tokio::test]
    async fn a_failed_player_request_falls_back_to_the_watch_page() {
        let mut server = mockito::Server::new_async().await;
        let _p = server.mock("POST", "/youtubei/v1/player").match_query(Matcher::Any).with_status(500).create_async().await;
        let _w = server.mock("GET", "/watch").match_query(Matcher::Any).with_status(200).with_header("content-type", "text/html").with_body(WATCH_EN).create_async().await;
        assert!(matches!(run(&server).await.status, FetchStatus::Partial(_)));
    }

    /// A closed port stands in for a connection-level failure on the caption
    /// GET; `net::send_guarded` must not let YouTube's signed `baseUrl`
    /// (query, including `signature=`) leak into the degraded reason.
    #[tokio::test]
    async fn a_failed_transcript_request_leaks_no_signed_url() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let mut v: serde_json::Value = serde_json::from_str(EN).unwrap();
        v["captions"]["playerCaptionsTracklistRenderer"]["captionTracks"][0]["baseUrl"] =
            serde_json::json!(format!("http://127.0.0.1:{port}/api/timedtext?signature=SECRET"));
        let mut server = mockito::Server::new_async().await;
        let _p = server.mock("POST", "/youtubei/v1/player").match_query(Matcher::Any).with_status(200).with_body(v.to_string()).create_async().await;
        let s = run(&server).await;
        assert!(matches!(s.status, FetchStatus::Partial(_)), "{:?}", s.status);
        let FetchStatus::Partial(reason) = &s.status else { unreachable!() };
        assert!(!reason.contains("SECRET"), "{reason}");
        assert!(!reason.to_lowercase().contains("signature"), "{reason}");
    }
}
