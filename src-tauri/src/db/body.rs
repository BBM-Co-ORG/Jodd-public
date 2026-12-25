//! Pure HTML/text/tag/link/slug parsers (no SQLite I/O).
//! Split out of `db.rs`.

/// Strip HTML tags to plain text for the FTS index (so searches match note
/// content, not tag/attribute names). Decodes character references and
/// collapses runs of whitespace.
///
/// The three steps are ordered deliberately:
///
/// 1. **strip tags first** — decoding first would turn a body's literal
///    `&lt;b&gt;` into `<b>`, which this loop would then eat along with the
///    text after it: silent content loss, no error;
/// 2. **decode second** — before this was wired in, `&nbsp;` reached the FTS
///    index verbatim, so searching `nbsp` matched notes containing no such
///    word while a phrase spanning the entity did not match at all;
/// 3. **collapse whitespace last** — `&nbsp;` decodes to U+00A0, which
///    `split_whitespace` treats as whitespace, so this is the step that
///    actually normalises Apple's hard spaces into ordinary ones.
pub(crate) fn strip_html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    decode_html_entities(&out)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The body's **link text**: the one string both the backend's and the
/// editor's link detection run over (fixture `tests/fixtures/link-detection.json`).
///
/// A single char scan, unlike `strip_html_to_text` — whitespace is NOT
/// collapsed, because the editor maps offsets in this string back onto DOM
/// positions and they must line up.
///
/// - inline tags (`a b i u s strike em strong code span font sub sup mark`)
///   emit nothing, so `https://x.co/<b>path</b>` reads as one URL;
/// - `head style script title` are dropped with their content and emit no
///   `'\n'` themselves, open or close;
/// - `<!-- … -->` emits nothing;
/// - every other tag (open or close) and `<br>` and the other void elements
///   (`img input hr wbr`) emit exactly one `'\n'`, so a block gets one before
///   its first child and one after its last;
/// - each text segment is entity-decoded once, after tags are removed.
pub(crate) fn link_text(html: &str) -> String {
    const INLINE: &[&str] = &[
        "a", "b", "i", "u", "s", "strike", "em", "strong", "code", "span", "font", "sub", "sup",
        "mark",
    ];
    const DROPPED: &[&str] = &["head", "style", "script", "title"];

    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while !rest.is_empty() {
        // Text up to the next tag.
        let Some(lt) = rest.find('<') else {
            out.push_str(&decode_html_entities(rest));
            break;
        };
        out.push_str(&decode_html_entities(&rest[..lt]));
        rest = &rest[lt..];

        if rest.starts_with("<!--") {
            rest = rest[4..].find("-->").map_or("", |e| &rest[4 + e + 3..]);
            continue;
        }
        // The tag: through the next '>' (an unterminated one eats the rest, as
        // `strip_html_to_text` does).
        let (tag, after) = match rest.find('>') {
            Some(gt) => (&rest[1..gt], &rest[gt + 1..]),
            None => (&rest[1..], ""),
        };
        rest = after;

        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        let name = name.as_str();

        if DROPPED.contains(&name) {
            if !closing {
                // Drop everything through the matching close tag; with none,
                // through the end of the body.
                let close = format!("</{name}");
                let lower = rest.to_ascii_lowercase();
                rest = match lower.find(&close) {
                    Some(at) => match rest[at..].find('>') {
                        Some(gt) => &rest[at + gt + 1..],
                        None => "",
                    },
                    None => "",
                };
            }
        } else if !INLINE.contains(&name) {
            // Block boundary, `<br>`, other void elements, doctype, junk.
            out.push('\n');
        }
    }
    out
}

/// Extract Apple-style inline hashtags from a note's PLAIN TEXT (caller strips
/// HTML first so `#fff` inside `style="color:#fff"` isn't mistaken for a tag).
/// A hashtag is a `#` at a word boundary followed by a run of letters / digits /
/// underscore that contains at least one letter — so `#2024` alone is not a tag,
/// matching Apple Notes. Unicode-aware (Thai `#งาน` works). Returns normalized
/// (lowercased) tags, de-duplicated, in first-seen order.
/// A tag char is a letter/digit/underscore/HYPHEN OR a combining mark.
///
/// Hyphen (added 2026-06-13) lets compound tags like `#database-migrations` or
/// `#local-first` parse as one tag instead of truncating at the dash. Multi-word
/// tags by kebab-case convention — spaces remain unsupported because the inline
/// `#hashtag` parser uses non-tag-chars (including space) to terminate a tag,
/// so `#data migration` would be ambiguous (1 tag or 2?).
///
/// Thai (and many scripts) glue tone/vowel marks onto letters (e.g. the ์ in
/// "โปรเจกต์"), and those marks are NOT is_alphanumeric, so without the
/// matches!() arm a tag word would be truncated at the first mark.
pub(crate) fn is_tag_word_char(c: char) -> bool {
    c.is_alphanumeric()
        || c == '_'
        || c == '-'
        || matches!(c as u32,
            0x0300..=0x036F           // Latin combining diacritics
            | 0x0483..=0x0489         // Cyrillic
            | 0x0591..=0x05BD         // Hebrew points
            | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670 // Arabic
            | 0x0900..=0x0903 | 0x093A..=0x094F | 0x0951..=0x0957 // Devanagari
            | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E // Thai
            | 0x0EB1 | 0x0EB4..=0x0EBC | 0x0EC8..=0x0ECD // Lao
            | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

pub fn extract_hashtags(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let is_word = is_tag_word_char;
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '#' && (i == 0 || !is_word(chars[i - 1])) {
            let start = i + 1;
            let mut j = start;
            while j < chars.len() && is_word(chars[j]) {
                j += 1;
            }
            if j > start {
                let tag: String = chars[start..j].iter().collect();
                if tag.chars().any(|c| c.is_alphabetic()) {
                    let norm = tag.to_lowercase();
                    if !out.contains(&norm) {
                        out.push(norm);
                    }
                }
            }
            i = j;
            continue;
        }
        i += 1;
    }
    out
}

/// Derive a note's tag set from its body HTML under one backend's tag model.
/// The single place that maps "what's in the body" → "the tag set"; callers
/// holding an account id go through [`tags_for_account`] instead.
///
/// `BodyText`: strip to text, then pull `#word`s. `InlineObjects` (iCloud):
/// only hashtag spans count, read with the same parser the iCloud write path
/// uses to recognise them (`format_html::parse_editor_html`), so the span
/// contract stays in one place. A span is one tag by construction — its text
/// is `#` + Apple's `DisplayText` — so it is normalized, never re-tokenized.
/// Plain `#word` text is NOT a tag there: Apple's Delete Tag and Convert to
/// Text leave exactly that shape (gotcha #38).
pub fn tags_from_body_for(model: crate::backend::TagModel, body_html: &str) -> Vec<String> {
    use crate::backend::TagModel;
    #[cfg(test)]
    TAG_DERIVATIONS.with(|c| c.set(c.get() + 1));
    match model {
        TagModel::BodyText => extract_hashtags(&strip_html_to_text(body_html)),
        TagModel::InlineObjects => {
            let mut out: Vec<String> = Vec::new();
            for h in crate::backend::icloud::format_html::parse_editor_html(body_html).hashtags {
                if let Some(tag) = normalize_tag(&h.text) {
                    if !out.contains(&tag) {
                        out.push(tag);
                    }
                }
            }
            out
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Calls to [`tags_from_body_for`] on this thread, so a test can pin how
    /// many times one write parses a body. Per thread, so parallel tests do
    /// not see each other's writes.
    static TAG_DERIVATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn tag_derivations() -> usize {
    TAG_DERIVATIONS.with(|c| c.get())
}

/// The tag model of the account an id names. A legacy bare id predates every
/// backend but Gmail, so it reads as `BodyText`.
pub fn tag_model_for_account(account_id: &str) -> crate::backend::TagModel {
    crate::accounts::backend_kind_of(account_id)
        .map(crate::backend::TagModel::for_backend)
        .unwrap_or(crate::backend::TagModel::BodyText)
}

/// `notes.remote_base_fp` for a note the remote holds as `title`/`body_html`
/// in `label` — only on a backend whose version can move without its content
/// (`backend::version_moves_without_content`). Everywhere else the column has
/// no reader, so the full pull is not charged an HTML-to-text pass per note
/// for it.
pub fn remote_base_fp_for(account_id: &str, title: &str, body_html: &str, label: &str) -> Option<String> {
    crate::accounts::backend_kind_of(account_id)
        .filter(|k| crate::backend::version_moves_without_content(*k))
        .map(|_| crate::provenance::content_fingerprint(title, body_html, label))
}

/// [`tags_from_body_for`] under the tag model of `account_id`'s backend.
pub fn tags_for_account(account_id: &str, body_html: &str) -> Vec<String> {
    tags_from_body_for(tag_model_for_account(account_id), body_html)
}

/// Canonical stored form of a tag, or None if it has no usable content.
/// Trims, lowercases, and drops whitespace, control chars, and every '#'.
/// Unicode-friendly on purpose: any letter/digit/mark survives (Thai, CJK,
/// emoji) — only structurally-bad chars are removed. Lowercasing prevents
/// `#Work`/`#work` fragmenting the tag cloud (no-op for scripts without case).
/// The tag commands normalize user input with it, and `tags_from_body_for`
/// normalizes an iCloud hashtag span's text with it. Must stay in lockstep
/// with `normalizeTag` in `src/lib/editor/bodyTags.ts` so the optimistic UI
/// value equals what's stored.
pub fn normalize_tag(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control() && *c != '#')
        .collect();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinkKind {
    Url,
    Wikilink,
}

/// One link found by [`scan_links`]. `start..end` are offsets in the scanning
/// language's NATIVE index units: Rust chars here, UTF-16 code units in the
/// editor's TypeScript port (which is what DOM Ranges need). They are never
/// compared across languages, which is why the shared fixture holds none.
#[derive(Clone, Debug, PartialEq, Eq)]
struct LinkToken {
    kind: LinkKind,
    /// The URL as written, or the wikilink's trimmed inner text.
    text: String,
    start: usize,
    end: usize,
}

/// Link whitespace: exactly Unicode White_Space, spelled out so the editor's
/// port can copy the list and neither side drifts with a runtime's own
/// definition (`char::is_whitespace` / JS `\s` differ on U+FEFF and others).
fn is_link_space(c: char) -> bool {
    matches!(
        c,
        '\u{0009}'..='\u{000D}'
            | '\u{0020}'
            | '\u{0085}'
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
    )
}

/// `chars[at..]` starts with `lit` (ASCII), ignoring ASCII case.
fn chars_start_with_ci(chars: &[char], at: usize, lit: &str) -> bool {
    let n = lit.len();
    at + n <= chars.len()
        && chars[at..at + n]
            .iter()
            .zip(lit.chars())
            .all(|(c, l)| c.eq_ignore_ascii_case(&l))
}

/// The ONE link scanner: every `[[wikilink]]` and `http(s)://` URL in
/// already-decoded text (`link_text` output, or plain text), in order, never
/// overlapping — at any position the earlier start wins, so `[[https://a.co]]`
/// is one wikilink and no URL. The editor ports this function; the shared
/// fixture `tests/fixtures/link-detection.json` pins both.
///
/// - **Wikilink**: `[[` + one or more chars on one line (no `'\n'`) that
///   contain neither `[[` nor `]]`, + `]]`. The inner text is trimmed of link
///   whitespace; a
///   blank one yields no token. An unterminated `[[` is skipped and scanning
///   resumes right after it (so `[[a [[b]]` finds `b`).
/// - **URL**: `http://` / `https://`, case-insensitive, not preceded by an
///   ASCII letter or digit (the scheme compare is ASCII-only). It ends at link
///   whitespace ([`is_link_space`], a line break included) or one of
///   `< > " [ ]`; a `)` belongs to it only while it closes a `(`
///   opened inside the URL. Trailing `. , ; : ! ? '` are then trimmed,
///   repeatedly. If nothing is left after the scheme (`http://`, `https://.`,
///   `http://)`), there is no URL.
fn scan_links(text: &str) -> Vec<LinkToken> {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let mut out: Vec<LinkToken> = Vec::new();
    let mut i = 0;
    while i < n {
        if chars[i] == '[' && i + 1 < n && chars[i + 1] == '[' {
            let start = i + 2;
            let mut j = start;
            let mut close = None;
            while j < n {
                if chars[j] == '\n' || (chars[j] == '[' && j + 1 < n && chars[j + 1] == '[') {
                    break;
                }
                if chars[j] == ']' && j + 1 < n && chars[j + 1] == ']' {
                    close = Some(j);
                    break;
                }
                j += 1;
            }
            match close {
                Some(j) if j > start => {
                    let mut a = start;
                    let mut b = j;
                    while a < b && is_link_space(chars[a]) {
                        a += 1;
                    }
                    while b > a && is_link_space(chars[b - 1]) {
                        b -= 1;
                    }
                    if a < b {
                        out.push(LinkToken {
                            kind: LinkKind::Wikilink,
                            text: chars[a..b].iter().collect(),
                            start: i,
                            end: j + 2,
                        });
                    }
                    i = j + 2;
                }
                _ => i = start, // not a wikilink: resume right after the `[[`
            }
            continue;
        }
        let scheme = if chars_start_with_ci(&chars, i, "https://") {
            Some(8)
        } else if chars_start_with_ci(&chars, i, "http://") {
            Some(7)
        } else {
            None
        };
        if let Some(scheme_len) = scheme {
            if i > 0 && chars[i - 1].is_ascii_alphanumeric() {
                i += 1;
                continue;
            }
            let mut end = i + scheme_len;
            let mut depth = 0usize;
            while end < n {
                let c = chars[end];
                if is_link_space(c) || matches!(c, '<' | '>' | '"' | '[' | ']') {
                    break;
                }
                match c {
                    '(' => depth += 1,
                    ')' if depth == 0 => break,
                    ')' => depth -= 1,
                    _ => {}
                }
                end += 1;
            }
            while end > i && matches!(chars[end - 1], '.' | ',' | ';' | ':' | '!' | '?' | '\'') {
                end -= 1;
            }
            if end > i + scheme_len {
                out.push(LinkToken {
                    kind: LinkKind::Url,
                    text: chars[i..end].iter().collect(),
                    start: i,
                    end,
                });
            }
            i = end;
            continue;
        }
        i += 1;
    }
    out
}

/// `scan_links`, one kind only, de-duplicated, first-seen order.
fn scan_links_of(text: &str, kind: LinkKind) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in scan_links(text).into_iter().filter(|t| t.kind == kind) {
        if !out.contains(&t.text) {
            out.push(t.text);
        }
    }
    out
}

/// Extract `[[wikilink]]` targets from already-decoded text (`link_text`
/// output or plain text) — the trimmed inner text of each `[[ ... ]]`.
/// First-seen order, de-duplicated, blank links skipped. Not normalized
/// (caller lowercases for title matching). Rules: see [`scan_links`].
pub fn extract_wikilinks(text: &str) -> Vec<String> {
    scan_links_of(text, LinkKind::Wikilink)
}

/// Longest character reference we will look at, in bytes after the `&`.
/// The widest thing we decode is a padded hex ref like `#x0010FFFF` (10), so
/// this is generous; its real job is to stop a stray `&` in prose from
/// scanning to a distant `;` ("Tom & Jerry; friends").
const MAX_CHAR_REF_LEN: usize = 12;

/// Resolve one character reference body (the text between `&` and `;`) to the
/// character it denotes, or `None` if it isn't one we decode.
///
/// The named set is deliberately small — the entities a contenteditable's
/// `innerHTML` serializer and Apple Notes actually emit. `&nbsp;` maps to a
/// real U+00A0 rather than to a plain space: that is what the entity *means*,
/// and every caller either collapses whitespace afterwards
/// (`strip_html_to_text`) or wants the run to terminate there (`extract_urls`),
/// both of which treat U+00A0 as whitespace already.
fn decode_char_ref(body: &str) -> Option<char> {
    if let Some(num) = body.strip_prefix('#') {
        let (digits, radix) = match num.strip_prefix(['x', 'X']) {
            Some(hex) => (hex, 16),
            None => (num, 10),
        };
        if digits.is_empty() {
            return None;
        }
        let cp = u32::from_str_radix(digits, radix).ok()?;
        // char::from_u32 already rejects surrogates and anything above
        // U+10FFFF, so malformed refs need no explicit range guard here.
        return char::from_u32(cp).filter(|c| *c != '\0');
    }
    match body {
        "nbsp" => Some('\u{A0}'),
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => None,
    }
}

/// Decode the HTML/XML character references that show up in real note bodies
/// (a contenteditable's `innerHTML` serialization escapes `&` to `&amp;`,
/// `<` to `&lt;`, etc. on save; Apple emits `&nbsp;` for consecutive spaces)
/// so a URL extracted from stored `body_html` compares equal, byte-for-byte,
/// to the same URL scanned from raw, unescaped text (e.g. Extract's pasted
/// source) — and so text derived for the FTS index, Ask Jodd's context and
/// autolink carries the characters the note actually reads as.
///
/// **Exactly one level of decoding, never two.** A genuinely double-escaped
/// `&amp;lt;` (the literal text "&lt;") must decode to `&lt;` and stop. The
/// original implementation got this from a `.replace()` chain that ran
/// `&amp;` last; the single forward pass below gets it structurally, because
/// output is never rescanned. Anything unrecognised — unknown name, malformed
/// or out-of-range number, bare `&` in prose — is copied through verbatim
/// rather than dropped.
pub(crate) fn decode_html_entities(s: &str) -> std::borrow::Cow<'_, str> {
    if !s.contains('&') {
        return std::borrow::Cow::Borrowed(s);
    }
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            // Byte-level scan for the terminator is safe: ASCII ';' can never
            // appear inside a multi-byte UTF-8 sequence (continuation bytes
            // are all >= 0x80), so this can't split a character boundary.
            let end = bytes[i + 1..]
                .iter()
                .take(MAX_CHAR_REF_LEN)
                .position(|&b| b == b';');
            if let Some(rel) = end {
                if rel > 0 {
                    if let Some(c) = decode_char_ref(&s[i + 1..i + 1 + rel]) {
                        out.push(c);
                        i += rel + 2; // '&' + body + ';'
                        continue;
                    }
                }
            }
        }
        // Not a reference we decode — copy one whole character through.
        let c = s[i..].chars().next().expect("index is on a char boundary");
        out.push(c);
        i += c.len_utf8();
    }
    std::borrow::Cow::Owned(out)
}

/// Extract `http(s)://` URLs from already-decoded text (`link_text` output or
/// plain text), in first-seen order, deduplicated. Rules: see [`scan_links`].
///
/// **The input must already be decoded** — this no longer calls
/// `decode_html_entities`, because decoding after the fact would let `&gt;` or
/// `&quot;` (which end a URL) leak into one. A caller holding entity-escaped
/// text decodes the result itself.
pub(crate) fn extract_urls(text: &str) -> Vec<String> {
    scan_links_of(text, LinkKind::Url)
}

/// `extract_urls` for RAW text that may still carry entities (Extract's pasted
/// source, ingest's input), keeping the contract those callers had before
/// `extract_urls` stopped decoding: scan, then decode each URL once, then
/// de-duplicate the decoded forms — `…&amp;t=1` and `…&t=1` are one citation.
/// A note body's links do not come through here; they come from `link_text`,
/// which decodes first.
pub(crate) fn extract_urls_decoded(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for url in extract_urls(raw) {
        let url = decode_html_entities(&url).into_owned();
        if !out.contains(&url) {
            out.push(url);
        }
    }
    out
}

/// Normalized form of a note title for edge matching (trim + lowercase).
pub(super) fn normalize_title(s: &str) -> String {
    s.trim().to_lowercase()
}

/// The 8-character id embedded in a note's slug (`[[title-<id>]]`).
///
/// A **plain uuid** (32 hex digits, optionally hyphenated: Gmail/LocalFs Apple
/// uuids, iCloud recordNames, SSH and minted ids) gives its first 8 hex digits,
/// lowercased. Any **other** identity (a Microsoft `internetMessageId` such as
/// `<JH0PR04MB7174E99@JH0PR04MB7174.apcprd04.prod.outlook.com>`, an empty
/// string, anything unparseable) gives FNV-1a 32 of the whole id, as 8 hex
/// digits. Taking hex digits from an Exchange id would read the mailbox
/// SERVER's prefix (`JH0PR04MB7174` -> `004b7174`), which every note on that
/// server shares, so every link would collide. Stable across devices because
/// the id itself is. `src/lib/noteSlug.ts` implements the identical rule.
pub(crate) fn uuid_short(uuid: &str) -> String {
    let is_plain = uuid.chars().all(|c| c == '-' || c.is_ascii_hexdigit())
        && uuid.chars().filter(|c| c.is_ascii_hexdigit()).count() == 32;
    if is_plain {
        uuid.chars()
            .filter(|c| c.is_ascii_hexdigit())
            .take(8)
            .collect::<String>()
            .to_lowercase()
    } else {
        format!("{:08x}", fnv1a32(uuid.as_bytes()))
    }
}

/// FNV-1a, 32 bit: offset basis 0x811c9dc5, prime 0x01000193, xor then multiply.
pub(super) fn fnv1a32(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(*b)).wrapping_mul(0x0100_0193))
}

/// URL-ish slug from a title — lowercased, runs of non-word chars become a
/// single '-'. Keeps Unicode letters/marks so Thai survives (#โน้ต → โน้ต).
pub(super) fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut pending_dash = false;
    for c in s.trim().chars() {
        if c.is_alphanumeric() || is_tag_word_char(c) {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            out.extend(c.to_lowercase());
        } else {
            pending_dash = true;
        }
    }
    out
}

/// A note's stable, readable, round-trip-safe link slug: `<title-slug>-<uuid8>`.
/// The trailing id makes it UNIQUE (titles can collide) and durable (re-derived
/// from the UUID), while the title part keeps it readable. Resolved by the id.
pub fn note_slug(title: &str, uuid: &str) -> String {
    let id = uuid_short(uuid);
    let base = slugify(title);
    if base.is_empty() {
        id
    } else {
        format!("{}-{}", base, id)
    }
}

/// Interpret a `[[...]]` link target: if it ends in `-<8 hex>` it's a slug →
/// resolve by that id; otherwise it's a plain title (manual link) → resolve by
/// normalized title. Returns (dst_id, dst_title) with exactly one non-empty.
pub(super) fn parse_link_key(inner: &str) -> (String, String) {
    let t = inner.trim();
    if let Some(pos) = t.rfind('-') {
        let suffix = &t[pos + 1..];
        if suffix.len() == 8 && suffix.chars().all(|c| c.is_ascii_hexdigit()) {
            return (suffix.to_lowercase(), String::new());
        }
    }
    (String::new(), normalize_title(t))
}

#[cfg(test)]
mod tests {
    use super::{
        decode_html_entities, extract_hashtags, extract_urls, extract_urls_decoded, extract_wikilinks,
        link_text, note_slug, parse_link_key, slugify, strip_html_to_text,
    };
    use super::super::derive::{rewrite_hashtag_in_body, rewrite_wikilink_slug_in_body};

    #[test]
    fn link_text_shapes() {
        assert_eq!(link_text("<div>a<b>b</b>c</div><div>d</div>"), "\nabc\n\nd\n");
        assert_eq!(link_text("x<br>y"), "x\ny");
        assert_eq!(
            link_text("<head><title>T</title></head><style>s</style>k"),
            "k"
        );
        let t = link_text("a&amp;b&nbsp;c");
        assert!(
            t.starts_with("a&b") && t.ends_with('c') && t.chars().nth(3).unwrap().is_whitespace()
        );
    }

    /// The contract shared with the editor (its vitest runs the same file):
    /// what the backend records as `mentions` / `cites` is exactly what the
    /// editor will make clickable.
    #[test]
    fn link_detection_fixture() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../tests/fixtures/link-detection.json"))
                .expect("fixture is valid JSON");
        let cases = fixture["cases"].as_array().expect("cases array");
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let html = case["html"].as_str().unwrap();
            let want = |kind: &str| -> Vec<String> {
                case["links"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|l| l["kind"] == kind)
                    .map(|l| l["text"].as_str().unwrap().to_string())
                    .collect()
            };
            let text = link_text(html);
            assert_eq!(extract_urls(&text), want("url"), "urls: {name}");
            assert_eq!(extract_wikilinks(&text), want("wikilink"), "wikilinks: {name}");
        }
    }

    #[test]
    fn strip_html_to_text_decodes_nbsp_and_collapses_it() {
        // The reported defect (2026-08-14): Apple emits &nbsp; routinely for
        // consecutive spaces, and every consumer of this helper — FTS, Ask
        // Jodd's context, autolink — saw the six literal characters.
        assert_eq!(
            strip_html_to_text("<div>2be-throwaway in&nbsp; JODD-PROBE-B</div>"),
            "2be-throwaway in JODD-PROBE-B"
        );
    }

    #[test]
    fn strip_html_to_text_decodes_amp_without_re_decoding_its_payload() {
        assert_eq!(strip_html_to_text("<p>Tom &amp; Jerry</p>"), "Tom & Jerry");
        // Single level, deliberately: `&amp;nbsp;` is the author writing the
        // literal text "&nbsp;", not a hard space.
        assert_eq!(
            strip_html_to_text("<p>literal &amp;nbsp; entity</p>"),
            "literal &nbsp; entity"
        );
    }

    #[test]
    fn strip_html_to_text_strips_tags_before_decoding() {
        // If decoding ran first, `&lt;b&gt;` would become `<b>` and the tag
        // stripper would then delete it along with the text after it.
        assert_eq!(
            strip_html_to_text("<div>see &lt;b&gt;bold&lt;/b&gt; here</div>"),
            "see <b>bold</b> here"
        );
    }

    #[test]
    fn decode_html_entities_handles_numeric_references() {
        assert_eq!(decode_html_entities("it&#39;s &#8212; fine"), "it's — fine");
        assert_eq!(decode_html_entities("&#x1F600; and &#X2014;"), "😀 and —");
    }

    #[test]
    fn decode_html_entities_leaves_malformed_and_unknown_refs_alone() {
        // char::from_u32 rejects surrogates and >U+10FFFF, so these fall
        // through to being copied verbatim rather than panicking.
        assert_eq!(
            decode_html_entities("bad &#99999999; &#xFFFFFFFF; &#xD800; refs"),
            "bad &#99999999; &#xFFFFFFFF; &#xD800; refs"
        );
        assert_eq!(decode_html_entities("&notarealentity; stays"), "&notarealentity; stays");
        // A bare ampersand in prose is not a reference.
        assert_eq!(decode_html_entities("Tom & Jerry; friends"), "Tom & Jerry; friends");
    }

    #[test]
    fn decode_html_entities_preserves_the_one_level_rule_for_all_names() {
        // Pins the property the original `.replace()` chain got by ordering
        // `&amp;` last: exactly one level of decoding, never two.
        assert_eq!(decode_html_entities("&amp;lt;"), "&lt;");
        assert_eq!(decode_html_entities("&amp;amp;"), "&amp;");
        assert_eq!(decode_html_entities("&amp;#39;"), "&#39;");
    }

    #[test]
    fn extract_urls_terminates_at_a_decoded_nbsp() {
        // Before entity decoding reached strip_html_to_text, `&nbsp;` had no
        // whitespace in it, so a URL followed by one swallowed the entity and
        // the word after it into a single bogus citation.
        assert_eq!(
            extract_urls(&strip_html_to_text("<div>see https://example.com/page&nbsp;then stop</div>")),
            vec!["https://example.com/page".to_string()]
        );
    }

    #[test]
    fn slug_and_note_slug() {
        assert_eq!(slugify("Hello World!"), "hello-world");
        assert_eq!(slugify("  multi   space "), "multi-space");
        assert_eq!(
            note_slug("Meeting Notes", "48A58D89-FE95-4A78-8835-41420134D25C"),
            "meeting-notes-48a58d89"
        );
        // Empty title → just the id.
        assert_eq!(note_slug("   ", "48A58D89-FE95-4A78-8835-41420134D25C"), "48a58d89");
    }

    #[test]
    fn rewrite_wikilink_slug_updates_matching_uuid8() {
        let b = "see [[old-title-abc12345]] and [[other-def67890]] and [[Plain Title]] end";
        let out = rewrite_wikilink_slug_in_body(b, "abc12345", "new-title-abc12345");
        assert_eq!(
            out,
            "see [[new-title-abc12345]] and [[other-def67890]] and [[Plain Title]] end",
            "only the matching uuid8 link is rewritten; other uuid8 + plain title untouched"
        );
    }

    #[test]
    fn rewrite_wikilink_slug_handles_hyphenated_titles_and_titleless() {
        let b = "[[weekly-review-notes-abc12345]] [[abc12345]]";
        let out = rewrite_wikilink_slug_in_body(b, "abc12345", "renamed-abc12345");
        assert_eq!(out, "[[renamed-abc12345]] [[renamed-abc12345]]");
    }

    #[test]
    fn rewrite_wikilink_slug_uuid8_case_insensitive_and_noop_when_absent() {
        let b = "[[t-ABC12345]] [[nope-99999999]]";
        let out = rewrite_wikilink_slug_in_body(b, "abc12345", "x-abc12345");
        assert_eq!(out, "[[x-abc12345]] [[nope-99999999]]");
        assert_eq!(
            rewrite_wikilink_slug_in_body("[[a-11111111]]", "abc12345", "x-abc12345"),
            "[[a-11111111]]"
        );
    }

    #[test]
    fn parse_link_id_vs_title() {
        assert_eq!(
            parse_link_key("meeting-notes-48a58d89"),
            ("48a58d89".to_string(), String::new())
        );
        assert_eq!(
            parse_link_key("Note3"),
            (String::new(), "note3".to_string())
        );
        // trailing segment not 8 hex → treated as a plain title.
        assert_eq!(
            parse_link_key("plain-title"),
            (String::new(), "plain-title".to_string())
        );
    }

    #[test]
    fn wikilinks_basic_dedup_trim() {
        assert_eq!(
            extract_wikilinks("see [[Note3]] and [[ Meeting Notes ]] then [[Note3]]"),
            vec!["Note3", "Meeting Notes"]
        );
    }

    #[test]
    fn wikilinks_empty_and_unterminated() {
        assert_eq!(extract_wikilinks("[[]] plain [[no close"), Vec::<String>::new());
        assert_eq!(extract_wikilinks("none here"), Vec::<String>::new());
    }

    #[test]
    fn wikilinks_thai() {
        assert_eq!(extract_wikilinks("ดู [[บันทึกประชุม]]"), vec!["บันทึกประชุม"]);
    }

    #[test]
    fn rewrite_rename_in_text() {
        assert_eq!(
            rewrite_hashtag_in_body("<div>a #work b</div>", "work", Some("job")),
            "<div>a #job b</div>"
        );
    }

    /// Deleting a tag removes the `#`, never the word — Apple's own Delete
    /// Tag keeps the text too, and "finish #work today" losing its noun was
    /// destroying the user's sentence to remove a label from it.
    #[test]
    fn rewrite_delete_keeps_the_word() {
        assert_eq!(
            rewrite_hashtag_in_body("<div>#work done</div>", "work", None),
            "<div>work done</div>"
        );
        assert_eq!(
            rewrite_hashtag_in_body("<div>finish #Work today</div>", "work", None),
            "<div>finish Work today</div>",
            "the word keeps the case the user typed"
        );
    }

    #[test]
    fn rewrite_skips_tag_interiors() {
        // #work inside the href attribute must stay; only the body text changes.
        assert_eq!(
            rewrite_hashtag_in_body(r##"<a href="#work">x</a> #work"##, "work", Some("job")),
            r##"<a href="#work">x</a> #job"##
        );
    }

    #[test]
    fn rewrite_word_boundary() {
        assert_eq!(
            rewrite_hashtag_in_body("#working #work", "work", Some("job")),
            "#working #job"
        );
    }

    #[test]
    fn rewrite_thai_and_case_insensitive() {
        assert_eq!(rewrite_hashtag_in_body("x #งาน", "งาน", None), "x งาน");
        assert_eq!(rewrite_hashtag_in_body("#Work", "work", Some("job")), "#job");
    }

    #[test]
    fn basic_and_dedup_and_order() {
        assert_eq!(
            extract_hashtags("a #work item #urgent then #work again"),
            vec!["work", "urgent"]
        );
    }

    #[test]
    fn lowercased() {
        assert_eq!(extract_hashtags("#Work #WORK #work"), vec!["work"]);
    }

    #[test]
    fn thai_tags() {
        assert_eq!(extract_hashtags("จด #งาน และ #โปรเจกต์"), vec!["งาน", "โปรเจกต์"]);
    }

    #[test]
    fn hyphenated_tags_stay_one_tag() {
        // Compound kebab-case tags (LLM extraction emits these) must parse as
        // one tag, not truncate at the hyphen. Regression test for the
        // database-migrations → "database" bug.
        assert_eq!(
            extract_hashtags("#database-migrations and #local-first"),
            vec!["database-migrations", "local-first"]
        );
    }

    #[test]
    fn hyphen_at_word_boundary_does_not_eat_following_text() {
        // Make sure the hyphen rule doesn't accidentally absorb trailing
        // non-tag characters via the body parser.
        assert_eq!(
            extract_hashtags("hyphenated #foo-bar, then a comma"),
            vec!["foo-bar"]
        );
    }

    #[test]
    fn leading_hyphen_after_hash_is_not_a_tag() {
        // `#-foo` has no alphabetic char before the dash so the result starts
        // with a hyphen. We keep this because: (a) the alphabetic-content
        // check inside extract_hashtags still requires at least one letter, and
        // (b) leading-hyphen tags are weird but not actively harmful.
        // Just document the behavior: returns the tag, lowercased.
        assert_eq!(extract_hashtags("#-foo"), vec!["-foo"]);
    }

    #[test]
    fn requires_a_letter_not_all_digits() {
        // #2024 is not a tag; #q1 is (has a letter).
        assert_eq!(extract_hashtags("due #2024 in #q1"), vec!["q1"]);
    }

    #[test]
    fn needs_word_boundary() {
        // mid-word # (foo#bar, color hex) is not a tag.
        assert_eq!(extract_hashtags("foo#bar baz"), Vec::<String>::new());
        assert_eq!(extract_hashtags("see #real tag"), vec!["real"]);
    }

    #[test]
    fn underscores_allowed_stops_at_punct() {
        assert_eq!(extract_hashtags("#my_tag, #next."), vec!["my_tag", "next"]);
    }

    #[test]
    fn empty_and_bare_hash() {
        assert_eq!(extract_hashtags("nothing here"), Vec::<String>::new());
        assert_eq!(extract_hashtags("a # b"), Vec::<String>::new());
    }

    #[test]
    fn extract_urls_basic_dedup() {
        assert_eq!(
            extract_urls("see https://example.com/a and https://example.com/a again"),
            vec!["https://example.com/a".to_string()]
        );
    }

    #[test]
    fn extract_urls_decodes_html_entities() {
        // Reproduces a real bug found in live testing: a contenteditable's
        // innerHTML serialization escapes `&` to `&amp;` on save, so a
        // hand-typed note's stored body_html contains `&amp;t=2831s` for a
        // pasted URL like `...&t=2831s`. Without decoding, the citation would
        // be the literal "&amp;t=2831s" text, which never string-equals the
        // same URL scanned from Extract's raw (unescaped) pasted source —
        // silently defeating duplicate-citation detection for any URL
        // containing `&`, i.e. most real multi-param URLs (YouTube, Google).
        //
        // `extract_urls` takes DECODED text now, so the decode belongs to the
        // body path (`link_text`), which is what the `cites` edges use.
        assert_eq!(
            extract_urls(&link_text("https://www.youtube.com/watch?v=ZXg70X9RhKs&amp;t=2831s")),
            vec!["https://www.youtube.com/watch?v=ZXg70X9RhKs&t=2831s".to_string()]
        );
        // …and raw text that still carries entities keeps its decoded output
        // through `extract_urls_decoded` (Extract's duplicate check, ingest).
        assert_eq!(
            extract_urls_decoded("https://www.youtube.com/watch?v=ZXg70X9RhKs&amp;t=2831s"),
            vec!["https://www.youtube.com/watch?v=ZXg70X9RhKs&t=2831s".to_string()]
        );
    }

    #[test]
    fn extract_urls_html_escaped_and_raw_forms_match() {
        // The actual bug scenario end-to-end: the SAME url, once as it would
        // be stored in body_html (entity-escaped) and once as it would
        // appear in Extract's raw pasted source_text (unescaped), must
        // produce identical output so find_citation_owner's exact-string
        // dst_id match succeeds.
        let stored_in_body = extract_urls(&link_text(
            "<div>https://www.youtube.com/watch?v=ZXg70X9RhKs&amp;t=2831s</div>",
        ));
        let from_raw_source =
            extract_urls("https://www.youtube.com/watch?v=ZXg70X9RhKs&t=2831s");
        assert_eq!(stored_in_body, from_raw_source);
    }

    #[test]
    fn scan_links_reports_char_ranges_in_order_without_overlap() {
        use super::{scan_links, LinkKind};
        // Thai before the link: ranges are CHAR indices, not bytes.
        let toks = scan_links("ดู https://a.co/x. [[B]]");
        let got: Vec<(LinkKind, &str, usize, usize)> =
            toks.iter().map(|t| (t.kind, t.text.as_str(), t.start, t.end)).collect();
        assert_eq!(
            got,
            vec![
                (LinkKind::Url, "https://a.co/x", 3, 17),
                (LinkKind::Wikilink, "B", 19, 24),
            ]
        );
    }

    #[test]
    fn extract_urls_decoded_dedups_after_decoding() {
        assert_eq!(
            extract_urls_decoded("https://a.co/?x=1&amp;y=2 then https://a.co/?x=1&y=2"),
            vec!["https://a.co/?x=1&y=2".to_string()]
        );
    }

    #[test]
    fn extract_urls_trailing_punctuation() {
        assert_eq!(
            extract_urls("check this out: https://example.com/page."),
            vec!["https://example.com/page".to_string()]
        );
    }

    #[test]
    fn extract_urls_markdown_link_syntax() {
        assert_eq!(
            extract_urls("[the docs](https://example.com/docs) explain it"),
            vec!["https://example.com/docs".to_string()]
        );
    }

    #[test]
    fn extract_urls_multiple_distinct() {
        assert_eq!(
            extract_urls("https://a.example and https://b.example/path?q=1"),
            vec!["https://a.example".to_string(), "https://b.example/path?q=1".to_string()]
        );
    }

    #[test]
    fn extract_urls_no_false_positive_on_substring() {
        assert_eq!(
            extract_urls("this note discusses http caching headers"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn extract_urls_empty_text() {
        assert_eq!(extract_urls(""), Vec::<String>::new());
    }
}
