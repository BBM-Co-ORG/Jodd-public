//! Deterministic pre-flight classifier and confidence gate for the Extract
//! workflow.
//!
//! Pure functions only (no network, no SQLite, no LLM calls). See
//! `docs/superpowers/specs/2026-07-27-extract-input-router-design.md`.

use serde::{Deserialize, Serialize};

use crate::db::extract_urls;

const URL_ONLY_MAX_ALNUM: usize = 80;
const SHORT_TEXT_MAX_ALNUM: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostKind {
    Media,
    Repo,
    Article,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InputKind {
    Empty,
    UrlOnly {
        urls: Vec<String>,
        host_kind: HostKind,
    },
    Question,
    ShortText {
        char_count: usize,
    },
    Prose,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderCapabilities {
    pub configured: bool,
    pub can_fetch_url: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionId {
    ExtractNew,
    ExtractAppend,
    SearchNotes,
    SaveAsPlainNote,
    FetchThenExtract,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferedAction {
    pub id: ActionId,
    pub available: bool,
    pub unavailable_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputAnalysis {
    pub kind: InputKind,
    pub evidence: String,
    pub actions: Vec<OfferedAction>,
}

/// Pure predicate for gating low-confidence LLM extract envelopes before
/// writing to SQLite.
pub fn should_gate(confidence: Option<&str>) -> bool {
    confidence
        .map(|c| c.trim().eq_ignore_ascii_case("low"))
        .unwrap_or(false)
}

fn host_of(url: &str) -> &str {
    let after_scheme = url
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(url);
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    authority.split(':').next().unwrap_or("")
}

fn classify_host(url: &str) -> HostKind {
    let host = host_of(url).to_ascii_lowercase();
    let matches_domain = |d: &str| host == d || host.ends_with(&format!(".{d}"));
    if matches_domain("youtube.com")
        || matches_domain("youtu.be")
        || matches_domain("vimeo.com")
        || matches_domain("spotify.com")
    {
        HostKind::Media
    } else if matches_domain("github.com")
        || matches_domain("gitlab.com")
        || matches_domain("bitbucket.org")
    {
        HostKind::Repo
    } else {
        HostKind::Article
    }
}

fn count_alnum_after_removing_urls(text: &str, urls: &[String]) -> usize {
    let mut remainder = text.to_string();
    for u in urls {
        remainder = remainder.replace(u, " ");
    }
    remainder.chars().filter(|c| c.is_alphanumeric()).count()
}

fn looks_like_question(trimmed: &str) -> bool {
    let non_empty_lines: Vec<&str> = trimmed
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if non_empty_lines.is_empty() || non_empty_lines.len() > 2 {
        return false;
    }
    if trimmed.ends_with('?') || trimmed.ends_with('？') {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    let en_prefixes = ["what ", "why ", "how ", "should ", "can ", "is "];
    if en_prefixes.iter().any(|p| lower.starts_with(p)) {
        return true;
    }
    let th_markers = ["ทำไม", "อะไร", "ยังไง", "ไหม", "หรือเปล่า"];
    th_markers.iter().any(|m| trimmed.starts_with(m) || trimmed.ends_with(m))
}

pub fn classify_input(text: &str) -> InputKind {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return InputKind::Empty;
    }

    let urls = extract_urls(trimmed);
    if !urls.is_empty() {
        let remaining_alnum = count_alnum_after_removing_urls(trimmed, &urls);
        if remaining_alnum < URL_ONLY_MAX_ALNUM {
            let host_kind = classify_host(&urls[0]);
            return InputKind::UrlOnly { urls, host_kind };
        }
        return InputKind::Prose;
    }

    if looks_like_question(trimmed) {
        return InputKind::Question;
    }

    let alnum_count = trimmed.chars().filter(|c| c.is_alphanumeric()).count();
    if alnum_count < SHORT_TEXT_MAX_ALNUM {
        return InputKind::ShortText {
            char_count: trimmed.chars().count(),
        };
    }

    InputKind::Prose
}

pub fn actions_for(kind: &InputKind, caps: ProviderCapabilities) -> Vec<OfferedAction> {
    let extract_reason = if caps.configured {
        None
    } else {
        Some("Configure an AI provider in Settings to extract.".to_string())
    };
    let fetch_reason = if caps.can_fetch_url {
        None
    } else {
        Some("AI URL fetching is not enabled for this provider.".to_string())
    };

    let mut actions = vec![
        OfferedAction {
            id: ActionId::ExtractNew,
            available: caps.configured,
            unavailable_reason: extract_reason.clone(),
        },
        OfferedAction {
            id: ActionId::ExtractAppend,
            available: caps.configured,
            unavailable_reason: extract_reason,
        },
    ];

    match kind {
        InputKind::Empty => {}
        InputKind::UrlOnly { .. } => {
            actions.push(OfferedAction {
                id: ActionId::SaveAsPlainNote,
                available: true,
                unavailable_reason: None,
            });
            actions.push(OfferedAction {
                id: ActionId::FetchThenExtract,
                available: caps.can_fetch_url,
                unavailable_reason: fetch_reason,
            });
        }
        InputKind::Question => {
            actions.push(OfferedAction {
                id: ActionId::SearchNotes,
                available: true,
                unavailable_reason: None,
            });
            actions.push(OfferedAction {
                id: ActionId::SaveAsPlainNote,
                available: true,
                unavailable_reason: None,
            });
        }
        InputKind::ShortText { .. } => {
            actions.push(OfferedAction {
                id: ActionId::SaveAsPlainNote,
                available: true,
                unavailable_reason: None,
            });
        }
        InputKind::Prose => {}
    }

    actions
}

fn evidence_for(kind: &InputKind) -> String {
    match kind {
        InputKind::Empty => String::new(),
        InputKind::UrlOnly { host_kind, .. } => match host_kind {
            HostKind::Media => {
                "Video link only — nothing to extract yet. Try pasting the transcript too."
                    .to_string()
            }
            HostKind::Repo => "Repo link only".to_string(),
            HostKind::Article => "Article link only".to_string(),
        },
        InputKind::Question => "Looks like a question, not source material".to_string(),
        InputKind::ShortText { char_count } => format!(
            "Very short ({char_count} characters) — extraction may yield less than what you pasted"
        ),
        InputKind::Prose => String::new(),
    }
}

pub fn analyze_input(text: &str, caps: ProviderCapabilities) -> InputAnalysis {
    let kind = classify_input(text);
    let evidence = evidence_for(&kind);
    let actions = actions_for(&kind, caps);
    InputAnalysis {
        kind,
        evidence,
        actions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_db_youtube_urls_classify_as_url_only_media() {
        let samples = [
            "https://www.youtube.com/watch?v=ZXg70X9RhKs&t=2831s",
            "https://youtu.be/ZXg70X9RhKs",
            "https://www.youtube.com/watch?v=ZXg70X9RhKs\nwatch later",
            "  https://youtube.com/watch?v=ZXg70X9RhKs  ",
        ];
        for s in samples {
            match classify_input(s) {
                InputKind::UrlOnly { host_kind, urls } => {
                    assert_eq!(host_kind, HostKind::Media, "input={s:?}");
                    assert_eq!(urls.len(), 1);
                }
                other => panic!("expected UrlOnly(Media) for {s:?}, got {other:?}"),
            }
        }
    }

    #[test]
    fn real_db_prose_sources_classify_as_prose() {
        let settrade = "Debugging settrade-sdk session refresh: the token endpoint returns 401 when clock skew exceeds 30s. Workaround is to sync NTP and retry once with a fresh nonce before surfacing the auth error to the caller.";
        let hormones = "Autophagy is upregulated during extended fasting as insulin drops and glucagon rises. Lowering chronic cortisol through sleep hygiene and resistance training also supports metabolic flexibility without blunting recovery.";
        assert_eq!(classify_input(settrade), InputKind::Prose);
        assert_eq!(classify_input(hormones), InputKind::Prose);
    }

    #[test]
    fn url_followed_by_full_paragraph_is_prose() {
        let input = "https://example.com/post\n\nThis article explains in detail how distributed consensus works when network partitions happen across multiple availability zones and why quorum reads prevent stale data.";
        assert_eq!(classify_input(input), InputKind::Prose);
    }

    #[test]
    fn url_only_alnum_boundary_79_80_81() {
        let url = "https://example.com/a";
        let pad_79 = format!("{url} {}", "a".repeat(79));
        let pad_80 = format!("{url} {}", "a".repeat(80));
        let pad_81 = format!("{url} {}", "a".repeat(81));

        assert!(matches!(classify_input(&pad_79), InputKind::UrlOnly { .. }));
        assert_eq!(classify_input(&pad_80), InputKind::Prose);
        assert_eq!(classify_input(&pad_81), InputKind::Prose);
    }

    #[test]
    fn thai_and_english_questions_classify_as_question() {
        assert_eq!(classify_input("ทำไม sync ถึงช้า"), InputKind::Question);
        assert_eq!(classify_input("โน้ตนี้เก็บไว้ที่ไหนไหม"), InputKind::Question);
        assert_eq!(classify_input("How does FTS5 ranking work?"), InputKind::Question);
        assert_eq!(classify_input("What is the retry policy"), InputKind::Question);
    }

    #[test]
    fn repo_urls_classify_as_url_only_repo() {
        for url in [
            "https://github.com/BBM-Co-ORG/Jodd",
            "https://gitlab.com/org/repo",
            "https://bitbucket.org/org/repo",
        ] {
            assert_eq!(
                classify_input(url),
                InputKind::UrlOnly {
                    urls: vec![url.to_string()],
                    host_kind: HostKind::Repo,
                }
            );
        }
    }

    #[test]
    fn actions_for_matrix_matches_capabilities() {
        let unconfigured = ProviderCapabilities {
            configured: false,
            can_fetch_url: false,
        };
        let configured = ProviderCapabilities {
            configured: true,
            can_fetch_url: false,
        };

        let url_kind = InputKind::UrlOnly {
            urls: vec!["https://example.com".into()],
            host_kind: HostKind::Article,
        };
        let actions = actions_for(&url_kind, unconfigured);
        assert!(!actions.iter().find(|a| a.id == ActionId::ExtractNew).unwrap().available);
        assert!(actions.iter().find(|a| a.id == ActionId::SaveAsPlainNote).unwrap().available);
        assert!(!actions.iter().find(|a| a.id == ActionId::FetchThenExtract).unwrap().available);

        let q_actions = actions_for(&InputKind::Question, configured);
        assert!(q_actions.iter().find(|a| a.id == ActionId::ExtractNew).unwrap().available);
        assert!(q_actions.iter().find(|a| a.id == ActionId::SearchNotes).unwrap().available);
        assert!(q_actions.iter().find(|a| a.id == ActionId::SaveAsPlainNote).unwrap().available);
    }

    #[test]
    fn should_gate_only_gates_low_confidence() {
        assert!(should_gate(Some("low")));
        assert!(should_gate(Some(" LOW ")));
        assert!(!should_gate(Some("medium")));
        assert!(!should_gate(Some("high")));
        assert!(!should_gate(None));
    }
}
