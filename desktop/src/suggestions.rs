//! Address bar suggestions combining local bookmarks, browsing history,
//! recent search queries, and optional search engine autocomplete.

use std::{collections::HashSet, time::Duration};

use serde_json::Value;

use crate::store::{Bookmark, EngineChoice, HistoryEntry};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuggestionKind {
    Bookmark,
    History,
    Search,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuggestionItem {
    pub kind: SuggestionKind,
    pub label: String,
    pub subtitle: String,
    /// Value passed to `CrowBrowser::navigate` (URL for history/bookmark, query for search).
    pub target: String,
}

/// Returns true only when `input` looks like a search query rather than a direct URL,
/// local hostname, or IP address, so local addresses are never sent to remote suggest APIs.
pub fn should_fetch_remote_suggestions(input: &str) -> bool {
    let trimmed = input.trim();
    if trimmed.chars().count() < 2 || trimmed.len() > 120 {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("about:")
        || lower.starts_with("file:")
        || lower.starts_with("chrome:")
    {
        return false;
    }
    if !trimmed.chars().any(char::is_whitespace) {
        if lower == "localhost"
            || lower.starts_with("localhost:")
            || trimmed.parse::<std::net::IpAddr>().is_ok()
        {
            return false;
        }
        if let Ok(url) = url::Url::parse(&format!("https://{trimmed}"))
            && matches!(url.host(), Some(url::Host::Ipv4(_) | url::Host::Ipv6(_)))
        {
            return false;
        }
        // Skip bare domains like "github.com/foo" so typed URLs aren't sent to suggest APIs.
        if let Some(host_part) = trimmed.split('/').next()
            && host_part.contains('.')
            && !host_part.ends_with('.')
            && !host_part.starts_with('.')
        {
            return false;
        }
    }
    true
}

pub fn suggest_endpoint(engine: &EngineChoice, query: &str) -> Option<String> {
    let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    match engine {
        EngineChoice::Google => Some(format!(
            "https://suggestqueries.google.com/complete/search?client=firefox&q={encoded}"
        )),
        EngineChoice::DuckDuckGo => Some(format!(
            "https://duckduckgo.com/ac/?q={encoded}&type=list"
        )),
        EngineChoice::Bing => Some(format!(
            "https://api.bing.com/osjson.aspx?query={encoded}"
        )),
        EngineChoice::Brave => Some(format!(
            "https://search.brave.com/api/suggest?q={encoded}"
        )),
        EngineChoice::Custom(_) => None,
    }
}

pub fn parse_opensearch_suggestions(body: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let Some(list) = value.as_array().and_then(|arr| arr.get(1)).and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|item| item.as_str().map(str::trim))
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

pub async fn fetch_remote_suggestions(
    http: &reqwest::Client,
    engine: &EngineChoice,
    query: &str,
) -> Vec<String> {
    if !should_fetch_remote_suggestions(query) {
        return Vec::new();
    }
    let Some(endpoint) = suggest_endpoint(engine, query) else {
        return Vec::new();
    };
    let Ok(resp) = http
        .get(&endpoint)
        .timeout(Duration::from_millis(2500))
        .header(reqwest::header::USER_AGENT, "Crow-Browser")
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(text) = resp.text().await else {
        return Vec::new();
    };
    parse_opensearch_suggestions(&text)
}

/// Builds a ranked, deduplicated suggestion list from bookmarks, history, and remote search terms.
pub fn build_suggestions(
    raw_query: &str,
    bookmarks: &[Bookmark],
    history: &[HistoryEntry],
    remote_suggestions: &[String],
    engine_label: &str,
    max_items: usize,
) -> Vec<SuggestionItem> {
    let query = raw_query.trim();
    if query.is_empty() || max_items == 0 {
        return Vec::new();
    }
    let needle = query.to_ascii_lowercase();
    let mut seen_urls: HashSet<String> = HashSet::new();
    let mut seen_queries: HashSet<String> = HashSet::new();

    // 1. Score bookmarks & history entries.
    let mut local_scored: Vec<(u32, u64, SuggestionItem)> = Vec::new();

    for bm in bookmarks {
        let score = score_url_entry(&needle, &bm.title, &bm.url);
        if score > 0 && seen_urls.insert(normalize_dedup_url(&bm.url)) {
            let label = if bm.title.trim().is_empty() {
                crate::compact_address(&bm.url)
            } else {
                bm.title.clone()
            };
            local_scored.push((
                score + 20,
                bm.created_at,
                SuggestionItem {
                    kind: SuggestionKind::Bookmark,
                    label,
                    subtitle: crate::compact_address(&bm.url),
                    target: bm.url.clone(),
                },
            ));
        }
    }

    // Iterate newest history first so most recent visit wins dedup.
    let mut history_search_queries: Vec<String> = Vec::new();
    for entry in history.iter().rev() {
        if let Some(past_q) = &entry.query {
            let q_lower = past_q.trim().to_ascii_lowercase();
            if q_lower.contains(&needle)
                && q_lower != needle
                && seen_queries.insert(q_lower)
                && history_search_queries.len() < 3
            {
                history_search_queries.push(past_q.trim().to_owned());
            }
            continue;
        }
        let score = score_url_entry(&needle, &entry.title, &entry.url);
        if score > 0 && seen_urls.insert(normalize_dedup_url(&entry.url)) {
            let label = if entry.title.trim().is_empty() {
                crate::compact_address(&entry.url)
            } else {
                entry.title.clone()
            };
            local_scored.push((
                score,
                entry.visited_at,
                SuggestionItem {
                    kind: SuggestionKind::History,
                    label,
                    subtitle: crate::compact_address(&entry.url),
                    target: entry.url.clone(),
                },
            ));
        }
    }

    local_scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));

    let mut out = Vec::with_capacity(max_items);
    let local_cap = max_items.min(4);
    for (_, _, item) in local_scored.into_iter().take(local_cap) {
        out.push(item);
    }

    for past_q in history_search_queries {
        if out.len() >= max_items {
            break;
        }
        out.push(SuggestionItem {
            kind: SuggestionKind::Search,
            label: past_q.clone(),
            subtitle: format!("Recent {engine_label} search"),
            target: past_q,
        });
    }

    for term in remote_suggestions {
        if out.len() >= max_items {
            break;
        }
        let trimmed = term.trim();
        let lower = trimmed.to_ascii_lowercase();
        if trimmed.is_empty() || lower == needle || !seen_queries.insert(lower) {
            continue;
        }
        out.push(SuggestionItem {
            kind: SuggestionKind::Search,
            label: trimmed.to_owned(),
            subtitle: format!("{engine_label} suggestion"),
            target: trimmed.to_owned(),
        });
    }

    out
}

fn normalize_dedup_url(url: &str) -> String {
    url.trim_end_matches('/').to_ascii_lowercase()
}

fn score_url_entry(needle: &str, title: &str, url: &str) -> u32 {
    let title_lower = title.to_ascii_lowercase();
    let url_lower = url.to_ascii_lowercase();
    let host_lower = crate::compact_address(url).to_ascii_lowercase();
    let host_bare = host_lower.strip_prefix("www.").unwrap_or(&host_lower);
    if host_bare.starts_with(needle) || host_lower.starts_with(needle) {
        100
    } else if title_lower.starts_with(needle) {
        80
    } else if host_bare.contains(needle) {
        60
    } else if title_lower.contains(needle) {
        45
    } else if url_lower.contains(needle) {
        30
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_suggestions_skip_urls_and_local_hosts() {
        assert!(!should_fetch_remote_suggestions("a"));
        assert!(!should_fetch_remote_suggestions("https://example.com"));
        assert!(!should_fetch_remote_suggestions("http://localhost:8080"));
        assert!(!should_fetch_remote_suggestions("localhost"));
        assert!(!should_fetch_remote_suggestions("127.0.0.1"));
        assert!(!should_fetch_remote_suggestions("github.com/rust"));
        assert!(should_fetch_remote_suggestions("rust"));
        assert!(should_fetch_remote_suggestions("rust egui tutorial"));
    }

    #[test]
    fn parses_opensearch_json_array() {
        let payload = r#"["rust",["rust lang","rust book","rustup"]]"#;
        assert_eq!(
            parse_opensearch_suggestions(payload),
            vec!["rust lang", "rust book", "rustup"]
        );
        assert!(parse_opensearch_suggestions("not json").is_empty());
    }

    #[test]
    fn builds_ranked_deduplicated_suggestions() {
        let bookmarks = vec![Bookmark {
            id: 1,
            title: "Rust Programming Language".into(),
            url: "https://www.rust-lang.org/".into(),
            folder: "Bookmarks Bar".into(),
            created_at: 10,
        }];
        let history = vec![
            HistoryEntry {
                id: 1,
                url: "https://www.rust-lang.org".into(),
                title: "Rust".into(),
                query: None,
                visited_at: 20,
                tab_id: 1,
            },
            HistoryEntry {
                id: 2,
                url: "https://docs.rs/rust".into(),
                title: "Docs.rs".into(),
                query: None,
                visited_at: 30,
                tab_id: 1,
            },
            HistoryEntry {
                id: 3,
                url: "https://www.google.com/search?q=rust+async".into(),
                title: "rust async - Google Search".into(),
                query: Some("rust async".into()),
                visited_at: 40,
                tab_id: 1,
            },
        ];
        let remote = vec!["rust async".into(), "rust book".into()];
        let items = build_suggestions("rust", &bookmarks, &history, &remote, "Google", 6);
        assert_eq!(items[0].kind, SuggestionKind::Bookmark);
        assert_eq!(items[0].target, "https://www.rust-lang.org/");
        // Duplicate URL from history should be skipped.
        assert_eq!(
            items
                .iter()
                .filter(|item| item.target.contains("rust-lang.org"))
                .count(),
            1
        );
        // "rust async" appears once (deduped between history query and remote).
        assert_eq!(
            items.iter().filter(|item| item.target == "rust async").count(),
            1
        );
        assert!(items.iter().any(|item| item.target == "rust book"));
    }
}
