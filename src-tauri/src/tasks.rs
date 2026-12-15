//! Checklist task rows in a note body (spec 2026-11-19-properties-tasks-views §6.1–6.2).

/// One checklist row inside a note, in document order.
#[derive(Debug, Clone, serde::Serialize)]
pub struct TaskItem {
    /// 0-based position of this checkbox within the note, counting every
    /// checkbox regardless of state. Absolute — `set_task_state` (Task 8d)
    /// takes this index, so filtering by `include_done` must never renumber.
    pub index: usize,
    pub text: String,
    pub checked: bool,
    /// Nesting depth, `margin-left / 28` (Jodd's own convention — see
    /// `NoteEditor.svelte:443-460` and `taskify_checklists`'s
    /// `TASK_INDENT_PX`). 0 for a top-level row.
    pub level: usize,
    /// Due date read from the row text (`📅 YYYY-MM-DD` / `due: YYYY-MM-DD`),
    /// serialized as `YYYY-MM-DD`; omitted when the row has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<chrono::NaiveDate>,
}


/// The write side of the indent convention, imported rather than
/// re-declared: `taskify_checklists` stamps `margin-left: {28 × depth}px`
/// and this crate divides it back out. Two `const … = 28` declarations in
/// two crates, each with a comment pointing at the other, is the arrangement
/// that survives review and then drifts (finding I3).
use crate::llm::markdown::{TASK_INDENT_MAX_PX, TASK_INDENT_PX};

/// Deepest level the editor can round-trip, derived from the same pair of
/// constants the write side clamps with. A body carrying a deeper
/// `margin-left` (hand-edited, or authored elsewhere) reports the deepest
/// real level instead of one the editor could never produce.
const TASK_MAX_LEVEL: usize = TASK_INDENT_MAX_PX / TASK_INDENT_PX;

fn is_checkbox_input(node: &markup5ever_rcdom::Handle) -> bool {
    match &node.data {
        markup5ever_rcdom::NodeData::Element { name, attrs, .. } if &*name.local == "input" => {
            attrs
                .borrow()
                .iter()
                .any(|a| &*a.name.local == "type" && a.value.eq_ignore_ascii_case("checkbox"))
        }
        _ => false,
    }
}

fn element_attr(node: &markup5ever_rcdom::Handle, key: &str) -> Option<String> {
    match &node.data {
        markup5ever_rcdom::NodeData::Element { attrs, .. } => attrs
            .borrow()
            .iter()
            .find(|a| &*a.name.local == key)
            .map(|a| a.value.to_string()),
        _ => None,
    }
}

/// `margin-left: <n>px` out of a `style` attribute value, Jodd's only use of
/// inline style on a task row (see `is_margin_left_only` in
/// `llm/markdown.rs`).
fn margin_left_px(style: &str) -> Option<usize> {
    for decl in style.split(';') {
        let (prop, val) = decl.split_once(':')?;
        if prop.trim().eq_ignore_ascii_case("margin-left") {
            return val.trim().strip_suffix("px")?.parse().ok();
        }
    }
    None
}

/// Concatenate every text descendant of `row`, skipping the checkbox
/// `<input>` itself (it carries no text), and trim the result — the row's
/// "text content" the brief specifies.
fn row_text(row: &markup5ever_rcdom::Handle) -> String {
    fn walk(node: &markup5ever_rcdom::Handle, out: &mut String) {
        match &node.data {
            markup5ever_rcdom::NodeData::Text { contents } => out.push_str(&contents.borrow()),
            markup5ever_rcdom::NodeData::Element { .. } => {
                for child in node.children.borrow().iter() {
                    walk(child, out);
                }
            }
            _ => {}
        }
    }
    let mut out = String::new();
    for child in row.children.borrow().iter() {
        if is_checkbox_input(child) {
            continue;
        }
        walk(child, &mut out);
    }
    out.trim().to_string()
}

/// Document-order scan for checkbox rows. `node`'s children are walked in
/// order; when a child is a checkbox `<input>`, `node` is the row (Jodd's
/// task rows are `<div><input type="checkbox">...text</div>`, so the
/// checkbox's immediate parent is always the row) and a `TaskItem` is
/// recorded immediately — *before* recursing further — so the resulting
/// order is a true preorder walk, matching the byte order the HTML source
/// was written in.
///
/// This must equal `set_checkbox_state`'s byte-order tag scan (Task 8d):
/// that function counts `<input>` tags as it meets them scanning forward
/// through the raw bytes, which is exactly source/document order. A
/// two-pass version of this walk — record every direct-child checkbox of
/// `node` first, THEN recurse into `node`'s children — produces level order
/// instead: a checkbox nested one level deeper than a later sibling
/// checkbox would be emitted *after* it, even though it appears earlier in
/// the byte stream. `expect_text`/index-based callers (`set_task_state`)
/// rely on this function and the byte scanner agreeing on what "index N"
/// means, so the single interleaved pass below — recurse immediately after
/// recording, before moving to the next sibling — is load-bearing, not a
/// style choice. See `parse_tasks_and_set_checkbox_state_agree_on_nested_checkboxes`.
fn collect_tasks(node: &markup5ever_rcdom::Handle, out: &mut Vec<TaskItem>) {
    let children = node.children.borrow();
    for child in children.iter() {
        if is_checkbox_input(child) {
            let level = element_attr(node, "style")
                .and_then(|s| margin_left_px(&s))
                .map(|px| (px / TASK_INDENT_PX).min(TASK_MAX_LEVEL))
                .unwrap_or(0);
            let text = row_text(node);
            let due = crate::props::parse_due(&text);
            out.push(TaskItem {
                index: out.len(),
                text,
                checked: element_attr(child, "checked").is_some(),
                level,
                due,
            });
        }
        collect_tasks(child, out);
    }
}

/// Parse every checkbox row out of a note body, in document order. `index`
/// is the 0-based position of each `input[type=checkbox]` regardless of
/// state — callers that filter by `checked` must not renumber afterwards
/// (see `TaskItem::index`).
pub fn parse_tasks(body_html: &str) -> Vec<TaskItem> {
    use html5ever::tendril::TendrilSink;
    use markup5ever_rcdom::RcDom;

    let dom = html5ever::parse_fragment(
        RcDom::default(),
        Default::default(),
        html5ever::QualName::new(None, html5ever::ns!(html), html5ever::local_name!("body")),
        vec![],
        false,
    )
    .one(body_html);

    let mut tasks = Vec::new();
    if let Some(root) = dom.document.children.borrow().first().cloned() {
        collect_tasks(&root, &mut tasks);
    }
    tasks
}

/// Byte span of a single `<input ...>` (or `<input .../>`) tag starting at
/// `start` (the index of `<`), returning the exclusive end index past `>`.
fn find_tag_end(body: &str, start: usize) -> Option<usize> {
    let bytes = body.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        if bytes[i] == b'>' {
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

fn span_is_checkbox(span: &str) -> bool {
    let lower = span.to_ascii_lowercase();
    lower.contains("type=\"checkbox\"")
        || lower.contains("type='checkbox'")
        || lower.contains("type=checkbox")
}

/// Locate the `(start, end)` byte span of the `index`-th checkbox `<input>`
/// tag in document order, or return an out-of-range error naming the count.
fn find_checkbox_span(body_html: &str, index: usize) -> Result<(usize, usize), String> {
    let bytes = body_html.as_bytes();
    let mut checkbox_count = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<'
            && bytes[i..].len() >= 6
            && bytes[i + 1..i + 6].eq_ignore_ascii_case(b"input")
        {
            let Some(end) = find_tag_end(body_html, i) else {
                break;
            };
            let span = &body_html[i..end];
            if span_is_checkbox(span) {
                if checkbox_count == index {
                    return Ok((i, end));
                }
                checkbox_count += 1;
            }
            i = end;
            continue;
        }
        i += 1;
    }
    Err(format!(
        "Task index {index} is out of range: this note has {checkbox_count} task(s), valid indices are 0-{}. Call list_tasks for current indices.",
        checkbox_count.saturating_sub(1)
    ))
}

/// Mutate the `index`-th checkbox `<input>` tag in `body_html` in place —
/// byte-surgical, not a DOM round-trip. Shared by both the Tauri app and
/// `jodd-mcp` (spec 2026-11-30 §4.4) so indices and markup preservation match
/// identically.
pub fn set_checkbox_state(body_html: &str, index: usize, checked: bool) -> Result<String, String> {
    let (start, end) = find_checkbox_span(body_html, index)?;
    let span = &body_html[start..end];
    let new_span = mutate_checkbox_span(span, checked);
    let mut out = String::with_capacity(body_html.len() + new_span.len());
    out.push_str(&body_html[..start]);
    out.push_str(&new_span);
    out.push_str(&body_html[end..]);
    Ok(out)
}

fn mutate_checkbox_span(span: &str, checked: bool) -> String {
    let has_checked = {
        let lower = span.to_ascii_lowercase();
        let mut found = false;
        let bytes = lower.as_bytes();
        let mut idx = 0;
        while let Some(pos) = lower[idx..].find("checked") {
            let start = idx + pos;
            let end = start + "checked".len();
            let preceded_ok = start == 0 || bytes[start - 1].is_ascii_whitespace();
            let followed_ok = end >= bytes.len()
                || bytes[end].is_ascii_whitespace()
                || bytes[end] == b'='
                || bytes[end] == b'/'
                || bytes[end] == b'>';
            if preceded_ok && followed_ok {
                found = true;
                break;
            }
            idx = start + 1;
        }
        found
    };

    if checked {
        if has_checked {
            return span.to_string();
        }
        let trimmed = span.strip_suffix('>').expect("span always ends with '>'");
        if let Some(before_slash) = trimmed.strip_suffix('/') {
            format!("{before_slash} checked=\"\"/>")
        } else {
            format!("{trimmed} checked=\"\">")
        }
    } else {
        if !has_checked {
            return span.to_string();
        }
        let lower = span.to_ascii_lowercase();
        let bytes = lower.as_bytes();
        let mut start = 0usize;
        loop {
            let pos = lower[start..].find("checked").expect("checked is present");
            let attr_start = start + pos;
            let attr_end = attr_start + "checked".len();
            let preceded_ok =
                attr_start == 0 || bytes[attr_start - 1].is_ascii_whitespace();
            let followed_ok = attr_end >= bytes.len()
                || bytes[attr_end].is_ascii_whitespace()
                || bytes[attr_end] == b'='
                || bytes[attr_end] == b'/'
                || bytes[attr_end] == b'>';
            if preceded_ok && followed_ok {
                let mut value_end = attr_end;
                let rest = &span[attr_end..];
                if let Some(after_eq) = rest.strip_prefix('=') {
                    if let Some(q) = after_eq.chars().next() {
                        if q == '"' || q == '\'' {
                            if let Some(close) = after_eq[1..].find(q) {
                                value_end = attr_end + 1 + 1 + close + 1;
                            }
                        }
                    }
                }
                let mut remove_start = attr_start;
                let mut remove_end = value_end;
                if remove_start > 0 && span.as_bytes()[remove_start - 1] == b' ' {
                    remove_start -= 1;
                } else if remove_end < span.len() && span.as_bytes()[remove_end] == b' ' {
                    remove_end += 1;
                }
                let mut out = String::with_capacity(span.len());
                out.push_str(&span[..remove_start]);
                out.push_str(&span[remove_end..]);
                return out;
            }
            start = attr_start + 1;
        }
    }
}

/// Find the end of the task row's inner content starting right after the
/// checkbox `<input>` tag (`input_end`). Stops at the closing block tag
/// (`</div>`, `</li>`, `</p>`) or the start of a nested/sibling block tag
/// (`<div`, `<li`, `<p`, `<ul`, `<ol`, `<br`).
fn find_task_row_content_end(body_html: &str, input_end: usize) -> usize {
    let bytes = body_html.as_bytes();
    let mut i = input_end;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let Some(tag_end) = find_tag_end(body_html, i) else {
                return body_html.len();
            };
            let raw_tag = &body_html[i + 1..tag_end - 1].trim_start();
            let (is_close, rest) = if let Some(r) = raw_tag.strip_prefix('/') {
                (true, r.trim_start())
            } else {
                (false, *raw_tag)
            };
            let name_end = rest
                .find(|c: char| !c.is_ascii_alphanumeric())
                .unwrap_or(rest.len());
            let tag_name = &rest[..name_end];
            let is_block = tag_name.eq_ignore_ascii_case("div")
                || tag_name.eq_ignore_ascii_case("li")
                || tag_name.eq_ignore_ascii_case("p")
                || tag_name.eq_ignore_ascii_case("ul")
                || tag_name.eq_ignore_ascii_case("ol")
                || tag_name.eq_ignore_ascii_case("br");
            if is_block {
                // Both closing the current row block (`</div>`/`</li>`/`</p>`)
                // and opening a nested/following block end this row's text.
                let _ = is_close;
                return i;
            }
            i = tag_end;
            continue;
        }
        i += 1;
    }
    body_html.len()
}

/// Skip horizontal whitespace (ASCII space/tab, U+00A0, or `&nbsp;`) starting
/// at `pos` inside `s`, returning the new byte offset.
fn skip_html_ws(s: &str, mut pos: usize) -> usize {
    loop {
        let rest = &s[pos..];
        if rest.starts_with(' ') || rest.starts_with('\t') {
            pos += 1;
        } else if rest.starts_with('\u{00A0}') {
            pos += '\u{00A0}'.len_utf8();
        } else if rest.len() >= 6 && rest[..6].eq_ignore_ascii_case("&nbsp;") {
            pos += 6;
        } else {
            return pos;
        }
    }
}

/// Scan `row_html` (only outside `<...>` HTML tags) for all due-date token
/// byte spans (`📅 YYYY-MM-DD` or word-boundary `due: YYYY-MM-DD`), matching
/// `props::parse_due`'s date grammar.
fn find_due_token_spans(row_html: &str) -> Vec<(usize, usize)> {
    let bytes = row_html.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0usize;
    let mut in_tag = false;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            in_tag = true;
            i += 1;
            continue;
        }
        if bytes[i] == b'>' {
            in_tag = false;
            i += 1;
            continue;
        }
        if in_tag {
            i += 1;
            continue;
        }
        let rest = &row_html[i..];
        // Case 1: 📅 (\u{1F4C5}) + optional \u{FE0F} + ws + YYYY-MM-DD
        if rest.starts_with('📅') {
            let mut p = i + '📅'.len_utf8();
            if row_html[p..].starts_with('\u{FE0F}') {
                p += '\u{FE0F}'.len_utf8();
            }
            let d_start = skip_html_ws(row_html, p);
            if let Some(d_end) = match_iso_date_at(row_html, d_start) {
                spans.push((i, d_end));
                i = d_end;
                continue;
            }
            i += '📅'.len_utf8();
            continue;
        }
        // Case 2: word-boundary case-insensitive `due:` + ws + YYYY-MM-DD
        if rest.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("due:")) {
            let prev_ok = row_html[..i]
                .chars()
                .next_back()
                .map(|c| !c.is_alphanumeric())
                .unwrap_or(true);
            if prev_ok {
                let d_start = skip_html_ws(row_html, i + 4);
                if let Some(d_end) = match_iso_date_at(row_html, d_start) {
                    spans.push((i, d_end));
                    i = d_end;
                    continue;
                }
            }
        }
        // Advance one UTF-8 char.
        i += rest.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }
    spans
}

fn match_iso_date_at(s: &str, start: usize) -> Option<usize> {
    let rest = s.get(start..)?;
    if rest.len() < 10 {
        return None;
    }
    let slice = rest.get(..10)?;
    if crate::props::parse_iso_date(slice).is_none() {
        return None;
    }
    if rest.as_bytes().get(10).is_some_and(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(start + 10)
}

/// Set, replace, or clear the due date token on the `index`-th task row in
/// `body_html` — byte-surgical, never re-serializing surrounding markup
/// (spec 2026-11-30 §4.3–4.4). Writes canonical `📅 YYYY-MM-DD`.
pub fn set_task_due(
    body_html: &str,
    index: usize,
    due: Option<chrono::NaiveDate>,
) -> Result<String, String> {
    let (_input_start, input_end) = find_checkbox_span(body_html, index)?;
    let row_end = find_task_row_content_end(body_html, input_end);
    let row_html = &body_html[input_end..row_end];
    let spans = find_due_token_spans(row_html);

    let new_row = match due {
        Some(date) => {
            let canonical = format!("📅 {}", date.format("%Y-%m-%d"));
            if let Some(&(tok_start, tok_end)) = spans.last() {
                let mut r = String::with_capacity(row_html.len() + canonical.len());
                r.push_str(&row_html[..tok_start]);
                r.push_str(&canonical);
                r.push_str(&row_html[tok_end..]);
                r
            } else {
                // Append before any trailing whitespace in row_html.
                let trimmed = row_html.trim_end_matches(|c| c == ' ' || c == '\t');
                let suffix = &row_html[trimmed.len()..];
                let needs_space = !trimmed.is_empty()
                    && !trimmed.ends_with(' ')
                    && !trimmed.ends_with('\u{00A0}')
                    && !trimmed.to_ascii_lowercase().ends_with("&nbsp;");
                if needs_space {
                    format!("{trimmed} {canonical}{suffix}")
                } else {
                    format!("{trimmed}{canonical}{suffix}")
                }
            }
        }
        None => {
            if spans.is_empty() {
                return Ok(body_html.to_string());
            }
            // Strip every due token in reverse order so byte offsets stay valid,
            // also removing one adjacent space/&nbsp; so no double spaces remain.
            let mut r = row_html.to_string();
            for &(tok_start, tok_end) in spans.iter().rev() {
                let mut rm_start = tok_start;
                let mut rm_end = tok_end;
                let before = &r[..rm_start];
                if before.ends_with(' ') {
                    rm_start -= 1;
                } else if before.ends_with('\u{00A0}') {
                    rm_start -= '\u{00A0}'.len_utf8();
                } else if before.len() >= 6 && before[before.len() - 6..].eq_ignore_ascii_case("&nbsp;") {
                    rm_start -= 6;
                } else if r[rm_end..].starts_with(' ') {
                    rm_end += 1;
                }
                r.replace_range(rm_start..rm_end, "");
            }
            r
        }
    };

    let mut out = String::with_capacity(body_html.len() + 24);
    out.push_str(&body_html[..input_end]);
    out.push_str(&new_row);
    out.push_str(&body_html[row_end..]);
    Ok(out)
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::markdown::{TASK_INDENT_MAX_PX, TASK_INDENT_PX};

    #[test]
    fn parse_tasks_reads_state_order_and_depth() {
        let body = concat!(
            r#"<div><input type="checkbox" contenteditable="false">&nbsp;first</div>"#,
            r#"<div style="margin-left: 28px"><input type="checkbox" checked="" contenteditable="false">&nbsp;nested done</div>"#,
        );
        let tasks = parse_tasks(body);
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].index, 0);
        assert_eq!(tasks[0].text, "first");
        assert!(!tasks[0].checked);
        assert_eq!(tasks[0].level, 0);
        assert_eq!(tasks[1].index, 1);
        assert_eq!(tasks[1].text, "nested done");
        assert!(tasks[1].checked);
        assert_eq!(tasks[1].level, 1);
    }

    #[test]
    fn parse_tasks_preserves_inline_markup_in_text() {
        // Bold text and a link's anchor text must both survive into `text`.
        let body = concat!(
            r#"<div><input type="checkbox" contenteditable="false">"#,
            r#"&nbsp;Ship <strong>v2</strong> per the <a href="https://example.com/spec">spec</a></div>"#,
        );
        let tasks = parse_tasks(body);
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].text, "Ship v2 per the spec", "got: {:?}", tasks[0].text);
    }

    /// `level` shares the write side's scale and ceiling.
    #[test]
    fn task_level_shares_the_write_sides_scale_and_ceiling() {
        let body = format!(
            concat!(
                r#"<div style="margin-left: {}px"><input type="checkbox">&nbsp;three</div>"#,
                r#"<div style="margin-left: {}px"><input type="checkbox">&nbsp;absurd</div>"#,
            ),
            TASK_INDENT_PX * 3,
            TASK_INDENT_MAX_PX * 4,
        );
        let tasks = parse_tasks(&body);
        assert_eq!(tasks[0].level, 3, "must use the same 28px scale the writer stamps");
        assert_eq!(tasks[1].level, TASK_INDENT_MAX_PX / TASK_INDENT_PX,
            "deeper than the editor can round-trip clamps to the deepest real level");
    }

    #[test]
    fn due_is_read_from_row_text() {
        let body = r#"<div class="jodd-task"><input type="checkbox" contenteditable="false">&nbsp;ship 📅 2026-11-25</div>"#;
        let tasks = parse_tasks(body);
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].due, chrono::NaiveDate::from_ymd_opt(2026, 11, 25));
        assert!(tasks[0].text.contains("📅 2026-11-25"), "{:?}", tasks[0].text);
    }

    #[test]
    fn due_serializes_as_iso_and_is_omitted_when_none() {
        let body = concat!(
            r#"<div><input type="checkbox">&nbsp;a due: 2026-12-01</div>"#,
            r#"<div><input type="checkbox">&nbsp;b</div>"#,
        );
        let tasks = parse_tasks(body);
        let v = serde_json::to_value(&tasks).unwrap();
        assert_eq!(v[0]["due"], "2026-12-01");
        assert!(v[1].get("due").is_none(), "{v}");
        assert_eq!(v[1]["index"], 1);
        assert_eq!(v[1]["checked"], false);
        assert_eq!(v[1]["level"], 0);
    }

    #[test]
    fn indices_unchanged_on_icloud_and_ssh_shapes() {
        // What `icloud::format_html::render_paragraphs` emits for todo lines.
        let icloud = concat!(
            r#"<div>intro</div>"#,
            r#"<div class="jodd-task"><input type="checkbox" checked contenteditable="false">&nbsp;one</div>"#,
            r#"<div class="jodd-task" style="margin-left: 28px"><input type="checkbox" contenteditable="false">&nbsp;two</div>"#,
            r#"<div class="jodd-task"><input type="checkbox" contenteditable="false">&nbsp;three</div>"#,
        );
        let t = parse_tasks(icloud);
        assert_eq!(t.iter().map(|x| x.index).collect::<Vec<_>>(), vec![0, 1, 2]);
        assert_eq!(t.iter().map(|x| x.text.as_str()).collect::<Vec<_>>(), vec!["one", "two", "three"]);
        assert_eq!(t.iter().map(|x| x.checked).collect::<Vec<_>>(), vec![true, false, false]);
        assert_eq!(t[1].level, 1);

        // SSH: a Markdown file decoded by the real `ssh::file::decode`.
        let d = crate::backend::ssh::file::decode(
            "Notes/Inbox/t.md",
            b"# T\n\n- [ ] first\n- [x] second\n- [ ] third due: 2026-11-30\n",
        )
        .unwrap();
        let t = parse_tasks(&d.body_html);
        assert_eq!(t.iter().map(|x| x.index).collect::<Vec<_>>(), vec![0, 1, 2]);
        assert_eq!(t[0].text, "first");
        assert!(t[1].checked);
        assert_eq!(t[2].due, chrono::NaiveDate::from_ymd_opt(2026, 11, 30));
    }

    #[test]
    fn set_checkbox_state_is_byte_surgical_and_range_checked() {
        let html = r#"<div class="jodd-task" data-x="1"><input type="checkbox" contenteditable="false">&nbsp;one</div><div class="jodd-task"><input type="checkbox" checked="" contenteditable="false">&nbsp;two</div>"#;
        let checked = set_checkbox_state(html, 0, true).unwrap();
        assert_eq!(
            checked,
            r#"<div class="jodd-task" data-x="1"><input type="checkbox" contenteditable="false" checked="">&nbsp;one</div><div class="jodd-task"><input type="checkbox" checked="" contenteditable="false">&nbsp;two</div>"#
        );
        let unchecked = set_checkbox_state(&checked, 1, false).unwrap();
        assert_eq!(
            unchecked,
            r#"<div class="jodd-task" data-x="1"><input type="checkbox" contenteditable="false" checked="">&nbsp;one</div><div class="jodd-task"><input type="checkbox" contenteditable="false">&nbsp;two</div>"#
        );
        assert!(set_checkbox_state(html, 2, true).is_err());
    }

    #[test]
    fn set_task_due_appends_replaces_and_clears_surgically() {
        let d1 = chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let d2 = chrono::NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let html = concat!(
            r#"<div class="jodd-task"><input type="checkbox" contenteditable="false">&nbsp;ส่งรายงาน <b>ด่วน</b></div>"#,
            r#"<div class="jodd-task"><input type="checkbox" contenteditable="false">&nbsp;Call Bob due: 2026-11-30</div>"#,
        );

        // Append canonical 📅 date on task 0 without touching task 1 or <b> markup.
        let added = set_task_due(html, 0, Some(d1)).unwrap();
        assert!(added.contains(r#"&nbsp;ส่งรายงาน <b>ด่วน</b> 📅 2026-12-01</div>"#), "{added}");
        let parsed = parse_tasks(&added);
        assert_eq!(parsed[0].due, Some(d1));
        assert_eq!(parsed[1].due, chrono::NaiveDate::from_ymd_opt(2026, 11, 30));

        // Replace `due: YYYY-MM-DD` on task 1 with canonical 📅 date.
        let replaced = set_task_due(&added, 1, Some(d2)).unwrap();
        assert!(replaced.contains(r#"&nbsp;Call Bob 📅 2026-12-05</div>"#), "{replaced}");
        assert_eq!(parse_tasks(&replaced)[1].due, Some(d2));

        // Clear date cleanly without leaving double spaces.
        let cleared = set_task_due(&replaced, 1, None).unwrap();
        assert!(cleared.contains(r#"&nbsp;Call Bob</div>"#), "{cleared}");
        assert_eq!(parse_tasks(&cleared)[1].due, None);
        assert_eq!(parse_tasks(&cleared)[1].text, "Call Bob");
    }
}
