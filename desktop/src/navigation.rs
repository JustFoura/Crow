use std::net::IpAddr;

use url::{Host, Url};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchEngine {
    Google,
    DuckDuckGo,
    Bing,
    Brave,
}

impl SearchEngine {
    /// Engines offered in the in-app search engine picker.
    pub const UI_ENGINES: [Self; 3] = [Self::Google, Self::DuckDuckGo, Self::Bing];

    pub fn label(self) -> &'static str {
        match self {
            Self::Google => "Google",
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Bing => "Bing",
            Self::Brave => "Brave",
        }
    }

    pub fn from_api_name(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "google" => Some(Self::Google),
            "duckduckgo" => Some(Self::DuckDuckGo),
            "bing" => Some(Self::Bing),
            "brave" | "brave search" => Some(Self::Brave),
            _ => None,
        }
    }

    pub fn search_url(self, query: &str) -> String {
        let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
        match self {
            Self::Google => format!("https://www.google.com/search?q={encoded}"),
            Self::DuckDuckGo => format!("https://duckduckgo.com/?q={encoded}"),
            Self::Bing => format!("https://www.bing.com/search?q={encoded}"),
            Self::Brave => format!("https://search.brave.com/search?q={encoded}"),
        }
    }
}

use crate::store::{CustomSearchEngine, EngineChoice};

pub fn resolve_input(input: &str, engine: SearchEngine) -> Option<String> {
    resolve_input_with_choice(input, &EngineChoice::from_builtin(engine), &[])
}

pub fn resolve_input_with_choice(
    input: &str,
    engine: &EngineChoice,
    custom_engines: &[CustomSearchEngine],
) -> Option<String> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }

    let lowercase = input.to_ascii_lowercase();
    if lowercase.starts_with("http://")
        || lowercase.starts_with("https://")
        || lowercase.starts_with("about:")
    {
        return Some(input.to_owned());
    }

    Some(direct_host_url(input).unwrap_or_else(|| engine.search_url(input, custom_engines)))
}

fn direct_host_url(input: &str) -> Option<String> {
    if input.chars().any(char::is_whitespace) {
        return None;
    }

    if let Ok(address) = input.parse::<IpAddr>() {
        return Some(match address {
            IpAddr::V4(_) => format!("https://{input}"),
            IpAddr::V6(_) => format!("https://[{input}]"),
        });
    }

    let candidate = format!("https://{input}");
    let Ok(url) = Url::parse(&candidate) else {
        return None;
    };
    match url.host() {
        Some(Host::Ipv4(_) | Host::Ipv6(_)) => Some(candidate),
        Some(Host::Domain(host))
            if host.eq_ignore_ascii_case("localhost") || host.contains('.') =>
        {
            Some(candidate)
        }
        _ => None,
    }
}
