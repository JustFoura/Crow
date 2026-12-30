//! Lightweight release update checker against GitHub Releases.

use std::time::Duration;

use serde_json::Value;

pub const DEFAULT_RELEASES_API_URL: &str =
    "https://api.github.com/repos/JustFoura/Crow/releases/latest";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub release_url: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateCheckStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Failed(String),
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw
        .trim()
        .trim_start_matches('v')
        .trim_start_matches('V');
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

pub fn parse_github_release(body: &str, current_version: &str) -> Option<UpdateInfo> {
    let value: Value = serde_json::from_str(body).ok()?;
    if value.get("draft").and_then(Value::as_bool).unwrap_or(false) {
        return None;
    }
    let tag = value.get("tag_name").and_then(Value::as_str)?.trim();
    if !is_newer_version(current_version, tag) {
        return None;
    }
    let url = value
        .get("html_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
        .unwrap_or("https://github.com/JustFoura/Crow/releases");
    Some(UpdateInfo {
        version: tag.trim_start_matches(['v', 'V']).to_owned(),
        release_url: url.to_owned(),
    })
}

pub async fn check_for_update(current_version: &str) -> UpdateCheckStatus {
    let endpoint = std::env::var("CROW_UPDATE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_RELEASES_API_URL.to_owned());

    let client = reqwest::Client::new();
    let response = match client
        .get(&endpoint)
        .timeout(Duration::from_secs(8))
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .header(
            reqwest::header::USER_AGENT,
            format!("Crow-Browser/{current_version}"),
        )
        .send()
        .await
    {
        Ok(resp) => resp,
        Err(error) => return UpdateCheckStatus::Failed(error.to_string()),
    };

    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return UpdateCheckStatus::UpToDate;
    }
    if !response.status().is_success() {
        return UpdateCheckStatus::Failed(format!("HTTP {}", response.status().as_u16()));
    }
    let body = match response.text().await {
        Ok(text) => text,
        Err(error) => return UpdateCheckStatus::Failed(error.to_string()),
    };
    match parse_github_release(&body, current_version) {
        Some(info) => UpdateCheckStatus::Available(info),
        None => UpdateCheckStatus::UpToDate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parsing_and_comparison_work() {
        assert_eq!(parse_semver("0.1.0"), Some((0, 1, 0)));
        assert_eq!(parse_semver("v0.2.4"), Some((0, 2, 4)));
        assert_eq!(parse_semver("V1.0.0-rc1"), Some((1, 0, 0)));
        assert_eq!(parse_semver("invalid"), None);

        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.1.0", "0.2.0"));
        assert!(!is_newer_version("0.1.0", "v0.1.0"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
    }

    #[test]
    fn parses_github_release_payload_and_skips_drafts() {
        let newer = r#"{"tag_name":"v0.2.0","html_url":"https://github.com/JustFoura/Crow/releases/tag/v0.2.0","draft":false}"#;
        let info = parse_github_release(newer, "0.1.0").expect("should detect newer version");
        assert_eq!(info.version, "0.2.0");
        assert!(info.release_url.ends_with("/v0.2.0"));

        let same = r#"{"tag_name":"v0.1.0","html_url":"https://github.com/JustFoura/Crow/releases/tag/v0.1.0","draft":false}"#;
        assert_eq!(parse_github_release(same, "0.1.0"), None);

        let draft = r#"{"tag_name":"v0.9.0","html_url":"https://github.com/JustFoura/Crow/releases/tag/v0.9.0","draft":true}"#;
        assert_eq!(parse_github_release(draft, "0.1.0"), None);
    }
}
