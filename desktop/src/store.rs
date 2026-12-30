use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::{keybinds::Keybinds, navigation::SearchEngine, vault::Vault};

pub const CLOUDFLARE_DOH_URL: &str = "https://mozilla.cloudflare-dns.com/dns-query";
pub const DEFAULT_BOOKMARK_FOLDER: &str = "Bookmarks Bar";

pub const ZOOM_STEPS: &[f32] = &[
    0.25, 0.33, 0.50, 0.67, 0.75, 0.80, 0.90, 1.00, 1.10, 1.25, 1.50, 1.75, 2.00, 2.50, 3.00,
];

pub fn clamp_zoom(zoom: f32) -> f32 {
    if !zoom.is_finite() {
        1.0
    } else {
        zoom.clamp(ZOOM_STEPS[0], ZOOM_STEPS[ZOOM_STEPS.len() - 1])
    }
}

pub fn step_zoom(current: f32, direction: i32) -> f32 {
    let current = clamp_zoom(current);
    if direction > 0 {
        ZOOM_STEPS
            .iter()
            .copied()
            .find(|&step| step > current + 0.005)
            .unwrap_or(ZOOM_STEPS[ZOOM_STEPS.len() - 1])
    } else if direction < 0 {
        ZOOM_STEPS
            .iter()
            .rev()
            .copied()
            .find(|&step| step < current - 0.005)
            .unwrap_or(ZOOM_STEPS[0])
    } else {
        1.0
    }
}

pub fn site_key_from_url(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    Some(match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host,
    })
}

fn default_bookmark_folder() -> String {
    DEFAULT_BOOKMARK_FOLDER.to_owned()
}

fn default_true() -> bool {
    true
}

fn default_next_folder_id() -> u64 {
    1
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupBehavior {
    #[default]
    ReopenLastSession,
    StartFresh,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartupRestorePlan {
    AutoRestore {
        tabs: Vec<SavedTab>,
        folders: Vec<TabFolder>,
        active_tab: usize,
    },
    CrashPrompt {
        tabs: Vec<SavedTab>,
        folders: Vec<TabFolder>,
        active_tab: usize,
    },
    StartFreshWithOption {
        last_tabs: Vec<SavedTab>,
        last_folders: Vec<TabFolder>,
        last_active: usize,
    },
    Fresh,
}

pub fn has_restorable_tabs(tabs: &[SavedTab]) -> bool {
    tabs.iter()
        .any(|tab| !tab.url.trim().is_empty() && tab.url != "about:blank")
}

pub fn plan_startup_restore(state: &PersistedState) -> StartupRestorePlan {
    let saved_has_pages = has_restorable_tabs(&state.saved_tabs);
    if !state.clean_exit && saved_has_pages {
        return StartupRestorePlan::CrashPrompt {
            tabs: state.saved_tabs.clone(),
            folders: state.tab_folders.clone(),
            active_tab: state.active_tab,
        };
    }
    match state.settings.startup_behavior {
        StartupBehavior::ReopenLastSession if saved_has_pages => StartupRestorePlan::AutoRestore {
            tabs: state.saved_tabs.clone(),
            folders: state.tab_folders.clone(),
            active_tab: state.active_tab,
        },
        StartupBehavior::StartFresh if saved_has_pages => {
            StartupRestorePlan::StartFreshWithOption {
                last_tabs: state.saved_tabs.clone(),
                last_folders: state.tab_folders.clone(),
                last_active: state.active_tab,
            }
        }
        _ if has_restorable_tabs(&state.last_session_tabs) => {
            StartupRestorePlan::StartFreshWithOption {
                last_tabs: state.last_session_tabs.clone(),
                last_folders: state.last_session_folders.clone(),
                last_active: state.last_session_active_tab,
            }
        }
        _ => StartupRestorePlan::Fresh,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarSide {
    #[default]
    Right,
    Left,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomSearchEngine {
    pub id: String,
    pub name: String,
    pub url_template: String,
}

impl CustomSearchEngine {
    pub fn search_url(&self, query: &str) -> String {
        let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
        if self.url_template.contains("{query}") {
            self.url_template.replace("{query}", &encoded)
        } else if self.url_template.contains("%s") {
            self.url_template.replace("%s", &encoded)
        } else {
            format!("{}{encoded}", self.url_template)
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum EngineChoice {
    #[default]
    Google,
    DuckDuckGo,
    Bing,
    Brave,
    Custom(String),
}

impl EngineChoice {
    pub fn from_builtin(engine: SearchEngine) -> Self {
        match engine {
            SearchEngine::Google => Self::Google,
            SearchEngine::DuckDuckGo => Self::DuckDuckGo,
            SearchEngine::Bing => Self::Bing,
            SearchEngine::Brave => Self::Brave,
        }
    }

    pub fn as_builtin(&self) -> Option<SearchEngine> {
        match self {
            Self::Google => Some(SearchEngine::Google),
            Self::DuckDuckGo => Some(SearchEngine::DuckDuckGo),
            Self::Bing => Some(SearchEngine::Bing),
            Self::Brave => Some(SearchEngine::Brave),
            Self::Custom(_) => None,
        }
    }

    pub fn label<'a>(&self, custom_engines: &'a [CustomSearchEngine]) -> &'a str {
        match self {
            Self::Google => "Google",
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Bing => "Bing",
            Self::Brave => "Brave",
            Self::Custom(id) => custom_engines
                .iter()
                .find(|engine| &engine.id == id)
                .map(|engine| engine.name.as_str())
                .unwrap_or("Google"),
        }
    }

    pub fn search_url(&self, query: &str, custom_engines: &[CustomSearchEngine]) -> String {
        match self {
            Self::Google => SearchEngine::Google.search_url(query),
            Self::DuckDuckGo => SearchEngine::DuckDuckGo.search_url(query),
            Self::Bing => SearchEngine::Bing.search_url(query),
            Self::Brave => SearchEngine::Brave.search_url(query),
            Self::Custom(id) => custom_engines
                .iter()
                .find(|engine| &engine.id == id)
                .map(|engine| engine.search_url(query))
                .unwrap_or_else(|| SearchEngine::Google.search_url(query)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTab {
    pub tab_id: u64,
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub folder_id: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabFolder {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub collapsed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: u64,
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub query: Option<String>,
    pub visited_at: u64,
    pub tab_id: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub id: u64,
    pub title: String,
    pub url: String,
    #[serde(default = "default_bookmark_folder")]
    pub folder: String,
    pub created_at: u64,
}

pub fn normalize_bookmark_folder(folder: &str) -> String {
    let trimmed = folder.trim();
    if trimmed.is_empty() {
        DEFAULT_BOOKMARK_FOLDER.to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub fn bookmark_folders(bookmarks: &[Bookmark]) -> Vec<String> {
    let mut folders: Vec<String> = Vec::new();
    folders.push(DEFAULT_BOOKMARK_FOLDER.to_owned());
    let mut extras: Vec<String> = Vec::new();
    for bm in bookmarks {
        let f = normalize_bookmark_folder(&bm.folder);
        if f != DEFAULT_BOOKMARK_FOLDER && !extras.iter().any(|existing| existing == &f) {
            extras.push(f);
        }
    }
    extras.sort_by_key(|f| f.to_ascii_lowercase());
    folders.extend(extras);
    folders
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CookieKey {
    pub name: String,
    pub domain: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CookieInfo {
    pub name: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub session: bool,
}

impl CookieInfo {
    pub fn key(&self) -> CookieKey {
        CookieKey {
            name: self.name.clone(),
            domain: self.domain.clone(),
            path: self.path.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadState {
    InProgress,
    Failed,
    Done,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadRecord {
    pub guid: String,
    pub url: String,
    pub filename: String,
    #[serde(default)]
    pub path: Option<String>,
    pub state: DownloadState,
    #[serde(default)]
    pub received_bytes: u64,
    #[serde(default)]
    pub total_bytes: u64,
    pub started_at: u64,
    #[serde(default)]
    pub error: Option<String>,
}

/// Orders downloads in a single unified list:
/// current (in progress) at top, failed below that, done below that.
/// Within each group, newest items appear first.
pub fn sorted_download_indices(downloads: &[DownloadRecord]) -> Vec<usize> {
    let mut indices: Vec<usize> = (0..downloads.len()).collect();
    indices.sort_by_key(|&index| {
        let item = &downloads[index];
        let rank = match item.state {
            DownloadState::InProgress => 0_u8,
            DownloadState::Failed => 1_u8,
            DownloadState::Done => 2_u8,
        };
        (rank, std::cmp::Reverse(item.started_at), std::cmp::Reverse(index))
    });
    indices
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SitePermission {
    Camera,
    Microphone,
    Location,
    Notifications,
    Clipboard,
    Downloads,
}

impl SitePermission {
    pub const ALL: [Self; 6] = [
        Self::Camera,
        Self::Microphone,
        Self::Location,
        Self::Notifications,
        Self::Clipboard,
        Self::Downloads,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Camera => "Camera",
            Self::Microphone => "Microphone",
            Self::Location => "Location",
            Self::Notifications => "Notifications",
            Self::Clipboard => "Clipboard",
            Self::Downloads => "Downloads",
        }
    }

    pub fn from_bridge_name(name: &str) -> Option<Self> {
        match name {
            "camera" => Some(Self::Camera),
            "microphone" => Some(Self::Microphone),
            "location" => Some(Self::Location),
            "notifications" => Some(Self::Notifications),
            "clipboard" => Some(Self::Clipboard),
            "downloads" => Some(Self::Downloads),
            _ => None,
        }
    }

    pub fn cdp_permission_name(self) -> Option<&'static str> {
        match self {
            Self::Camera => Some("videoCapture"),
            Self::Microphone => Some("audioCapture"),
            Self::Location => Some("geolocation"),
            Self::Notifications => Some("notifications"),
            Self::Clipboard => Some("clipboardReadWrite"),
            Self::Downloads => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionDecision {
    #[default]
    Ask,
    Allow,
    Block,
}

impl PermissionDecision {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ask => "Ask",
            Self::Allow => "Allow",
            Self::Block => "Block",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PermissionDefaults {
    pub camera: PermissionDecision,
    pub microphone: PermissionDecision,
    pub location: PermissionDecision,
    pub notifications: PermissionDecision,
    pub clipboard: PermissionDecision,
    pub downloads: PermissionDecision,
}

impl Default for PermissionDefaults {
    fn default() -> Self {
        Self {
            camera: PermissionDecision::Ask,
            microphone: PermissionDecision::Ask,
            location: PermissionDecision::Ask,
            notifications: PermissionDecision::Ask,
            clipboard: PermissionDecision::Ask,
            downloads: PermissionDecision::Ask,
        }
    }
}

impl PermissionDefaults {
    pub fn get(&self, kind: SitePermission) -> PermissionDecision {
        match kind {
            SitePermission::Camera => self.camera,
            SitePermission::Microphone => self.microphone,
            SitePermission::Location => self.location,
            SitePermission::Notifications => self.notifications,
            SitePermission::Clipboard => self.clipboard,
            SitePermission::Downloads => self.downloads,
        }
    }

    pub fn set(&mut self, kind: SitePermission, decision: PermissionDecision) {
        match kind {
            SitePermission::Camera => self.camera = decision,
            SitePermission::Microphone => self.microphone = decision,
            SitePermission::Location => self.location = decision,
            SitePermission::Notifications => self.notifications = decision,
            SitePermission::Clipboard => self.clipboard = decision,
            SitePermission::Downloads => self.downloads = decision,
        }
    }
}

pub fn effective_permission(
    origin: &str,
    kind: SitePermission,
    site_permissions: &HashMap<String, HashMap<SitePermission, PermissionDecision>>,
    defaults: &PermissionDefaults,
) -> PermissionDecision {
    if let Some(decision) = site_permissions
        .get(origin)
        .and_then(|map| map.get(&kind))
        .copied()
        && decision != PermissionDecision::Ask
    {
        return decision;
    }
    defaults.get(kind)
}

/// Strips path traversal, directory separators, leading dots, and control chars
/// from a website-supplied download filename so files stay strictly inside the
/// chosen destination folder.
pub fn sanitize_download_filename(raw: &str) -> String {
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(raw)
        .trim();
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control() && *c != '\0')
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            other => other,
        })
        .collect();
    let trimmed = cleaned.trim().trim_start_matches('.');
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "download".to_owned()
    } else if trimmed.chars().count() > 140 {
        trimmed.chars().take(140).collect()
    } else {
        trimmed.to_owned()
    }
}

pub fn unique_destination_path(dir: &std::path::Path, filename: &str) -> PathBuf {
    let safe = sanitize_download_filename(filename);
    let candidate = dir.join(&safe);
    if !candidate.exists() {
        return candidate;
    }
    let path = std::path::Path::new(&safe);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("download");
    let ext = path.extension().and_then(|e| e.to_str());
    for n in 1..=999 {
        let numbered = match ext {
            Some(ext) => format!("{stem} ({n}).{ext}"),
            None => format!("{stem} ({n})"),
        };
        let next = dir.join(numbered);
        if !next.exists() {
            return next;
        }
    }
    dir.join(format!("{stem}-{}", now_unix()))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme_mode: ThemeMode,
    pub sidebar_side: SidebarSide,
    pub sidebar_visible: bool,
    pub sidebar_width: f32,
    pub compact_tabs: bool,
    pub bookmarks_bar_visible: bool,
    pub search_suggestions_enabled: bool,
    pub startup_behavior: StartupBehavior,
    #[serde(default = "default_true")]
    pub check_updates: bool,
    pub permission_defaults: PermissionDefaults,
    pub default_engine: EngineChoice,
    pub custom_engines: Vec<CustomSearchEngine>,
    pub doh_enabled: bool,
    #[serde(default)]
    pub keybinds: Keybinds,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::Dark,
            sidebar_side: SidebarSide::Right,
            sidebar_visible: true,
            sidebar_width: 288.0,
            compact_tabs: false,
            bookmarks_bar_visible: false,
            search_suggestions_enabled: true,
            startup_behavior: StartupBehavior::ReopenLastSession,
            check_updates: true,
            permission_defaults: PermissionDefaults::default(),
            default_engine: EngineChoice::Google,
            custom_engines: Vec::new(),
            doh_enabled: false,
            keybinds: Keybinds::default(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedState {
    pub settings: AppSettings,
    pub saved_tabs: Vec<SavedTab>,
    #[serde(default)]
    pub tab_folders: Vec<TabFolder>,
    pub active_tab: usize,
    pub next_tab_id: u64,
    #[serde(default = "default_next_folder_id")]
    pub next_folder_id: u64,
    pub next_history_id: u64,
    pub next_bookmark_id: u64,
    pub site_zooms: HashMap<String, f32>,
    pub muted_sites: HashSet<String>,
    #[serde(default)]
    pub site_permissions: HashMap<String, HashMap<SitePermission, PermissionDecision>>,
    #[serde(default = "default_true")]
    pub clean_exit: bool,
    #[serde(default)]
    pub last_session_tabs: Vec<SavedTab>,
    #[serde(default)]
    pub last_session_folders: Vec<TabFolder>,
    #[serde(default)]
    pub last_session_active_tab: usize,
    #[serde(default)]
    pub dismissed_update_version: Option<String>,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            settings: AppSettings::default(),
            saved_tabs: Vec::new(),
            tab_folders: Vec::new(),
            active_tab: 0,
            next_tab_id: 1,
            next_folder_id: 1,
            next_history_id: 1,
            next_bookmark_id: 1,
            site_zooms: HashMap::new(),
            muted_sites: HashSet::new(),
            site_permissions: HashMap::new(),
            clean_exit: true,
            last_session_tabs: Vec::new(),
            last_session_folders: Vec::new(),
            last_session_active_tab: 0,
            dismissed_update_version: None,
        }
    }
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

pub fn data_root() -> Result<PathBuf> {
    #[cfg(target_os = "windows")]
    let root = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .context("LOCALAPPDATA is not set")?;
    #[cfg(target_os = "macos")]
    let root = std::env::var_os("HOME")
        .map(PathBuf::from)
        .context("HOME is not set")?
        .join("Library/Application Support");
    #[cfg(all(unix, not(target_os = "macos")))]
    let root = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|home| home.join(".local/share"))
        })
        .context("Could not determine the user data directory")?;
    Ok(root.join("Crow Browser"))
}

pub fn downloads_dir() -> PathBuf {
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(dir) = std::env::var_os("XDG_DOWNLOAD_DIR") {
        return PathBuf::from(dir);
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        return PathBuf::from(home).join("Downloads");
    }
    data_root()
        .map(|root| root.join("Downloads"))
        .unwrap_or_else(|_| PathBuf::from("."))
}

pub fn load_state(vault: &Vault) -> Result<PersistedState> {
    let root = data_root()?;
    let enc = root.join("state.enc");
    vault.migrate_legacy_plaintext::<PersistedState>(&root.join("state.json"), &enc)?;
    Ok(vault.load_json(&enc)?.unwrap_or_default())
}

pub fn save_state(vault: &Vault, state: &PersistedState) -> Result<()> {
    let root = data_root()?;
    vault.save_json(&root.join("state.enc"), state)
}

pub fn load_history(vault: &Vault) -> Result<Vec<HistoryEntry>> {
    let root = data_root()?;
    let enc = root.join("history.enc");
    vault.migrate_legacy_plaintext::<Vec<HistoryEntry>>(&root.join("history.json"), &enc)?;
    Ok(vault.load_json(&enc)?.unwrap_or_default())
}

pub fn save_history(vault: &Vault, history: &[HistoryEntry]) -> Result<()> {
    let root = data_root()?;
    vault.save_json(&root.join("history.enc"), &history)
}

pub fn load_bookmarks(vault: &Vault) -> Result<Vec<Bookmark>> {
    let root = data_root()?;
    let enc = root.join("bookmarks.enc");
    Ok(vault.load_json(&enc)?.unwrap_or_default())
}

pub fn save_bookmarks(vault: &Vault, bookmarks: &[Bookmark]) -> Result<()> {
    let root = data_root()?;
    vault.save_json(&root.join("bookmarks.enc"), &bookmarks)
}

pub fn load_downloads(vault: &Vault) -> Result<Vec<DownloadRecord>> {
    let root = data_root()?;
    let enc = root.join("downloads.enc");
    vault.migrate_legacy_plaintext::<Vec<DownloadRecord>>(&root.join("downloads.json"), &enc)?;
    let mut records: Vec<DownloadRecord> = vault.load_json(&enc)?.unwrap_or_default();
    // Any download that was still in progress when the browser exited is now failed.
    for record in &mut records {
        if record.state == DownloadState::InProgress {
            record.state = DownloadState::Failed;
            if record.error.is_none() {
                record.error = Some("Interrupted when browser closed".into());
            }
        }
    }
    Ok(records)
}

pub fn save_downloads(vault: &Vault, downloads: &[DownloadRecord]) -> Result<()> {
    let root = data_root()?;
    vault.save_json(&root.join("downloads.enc"), &downloads)
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let value = bytes as f64;
    if value >= GB {
        format!("{:.1} GB", value / GB)
    } else if value >= MB {
        format!("{:.1} MB", value / MB)
    } else if value >= KB {
        format!("{:.0} KB", value / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_relative_time(timestamp: u64) -> String {
    let now = now_unix();
    let delta = now.saturating_sub(timestamp);
    if delta < 60 {
        "Just now".into()
    } else if delta < 3600 {
        let m = delta / 60;
        format!("{m}m ago")
    } else if delta < 86_400 {
        let h = delta / 3600;
        format!("{h}h ago")
    } else {
        let d = delta / 86_400;
        if d == 1 {
            "Yesterday".into()
        } else {
            format!("{d}d ago")
        }
    }
}

pub fn extract_search_query(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let is_search_host = host.contains("google.")
        || host.contains("duckduckgo.")
        || host.contains("bing.")
        || host.contains("search.brave.");
    if !is_search_host {
        return None;
    }
    parsed.query_pairs().find_map(|(k, v)| {
        if (k == "q" || k == "query") && !v.trim().is_empty() {
            Some(v.into_owned())
        } else {
            None
        }
    })
}

pub fn sanitize_custom_engine(name: &str, url_template: &str) -> Result<CustomSearchEngine> {
    let name = name.trim();
    let template = url_template.trim();
    if name.is_empty() {
        anyhow::bail!("Enter a name for the search engine.");
    }
    if template.is_empty() {
        anyhow::bail!("Enter a search URL template (for example https://example.com/search?q=%s).");
    }
    let normalized = if template.starts_with("http://") || template.starts_with("https://") {
        template.to_owned()
    } else {
        format!("https://{template}")
    };
    let sample = normalized
        .replace("{query}", "crow")
        .replace("%s", "crow");
    url::Url::parse(&sample).context("Enter a valid http:// or https:// URL template.")?;
    let slug: String = name
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let id = format!("custom-{}-{}", slug.trim_matches('-'), now_unix());
    Ok(CustomSearchEngine {
        id,
        name: name.to_owned(),
        url_template: normalized,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloads_sort_current_failed_done() {
        let downloads = vec![
            DownloadRecord {
                guid: "done-old".into(),
                url: "https://a.test/1".into(),
                filename: "done-old.zip".into(),
                path: None,
                state: DownloadState::Done,
                received_bytes: 10,
                total_bytes: 10,
                started_at: 100,
                error: None,
            },
            DownloadRecord {
                guid: "fail-new".into(),
                url: "https://a.test/2".into(),
                filename: "fail-new.zip".into(),
                path: None,
                state: DownloadState::Failed,
                received_bytes: 2,
                total_bytes: 10,
                started_at: 200,
                error: Some("canceled".into()),
            },
            DownloadRecord {
                guid: "active".into(),
                url: "https://a.test/3".into(),
                filename: "active.zip".into(),
                path: None,
                state: DownloadState::InProgress,
                received_bytes: 5,
                total_bytes: 10,
                started_at: 50,
                error: None,
            },
            DownloadRecord {
                guid: "done-new".into(),
                url: "https://a.test/4".into(),
                filename: "done-new.zip".into(),
                path: None,
                state: DownloadState::Done,
                received_bytes: 10,
                total_bytes: 10,
                started_at: 300,
                error: None,
            },
        ];

        let order: Vec<&str> = sorted_download_indices(&downloads)
            .into_iter()
            .map(|i| downloads[i].guid.as_str())
            .collect();
        assert_eq!(order, vec!["active", "fail-new", "done-new", "done-old"]);
    }

    #[test]
    fn custom_engine_supports_query_placeholders() {
        let engine = CustomSearchEngine {
            id: "kagi".into(),
            name: "Kagi".into(),
            url_template: "https://kagi.com/search?q=%s".into(),
        };
        assert_eq!(
            engine.search_url("rust egui"),
            "https://kagi.com/search?q=rust+egui"
        );
        let engine2 = CustomSearchEngine {
            id: "startpage".into(),
            name: "Startpage".into(),
            url_template: "https://www.startpage.com/do/search?query={query}".into(),
        };
        assert_eq!(
            engine2.search_url("crow browser"),
            "https://www.startpage.com/do/search?query=crow+browser"
        );
    }

    #[test]
    fn extract_search_query_works_for_major_engines() {
        assert_eq!(
            extract_search_query("https://www.google.com/search?q=crow+browser").as_deref(),
            Some("crow browser")
        );
        assert_eq!(
            extract_search_query("https://duckduckgo.com/?q=rust+lang").as_deref(),
            Some("rust lang")
        );
        assert_eq!(extract_search_query("https://example.com/about"), None);
    }

    #[test]
    fn bookmark_folders_always_lead_with_bookmarks_bar_and_sort_extras() {
        let bookmarks = vec![
            Bookmark {
                id: 1,
                title: "Rust".into(),
                url: "https://www.rust-lang.org".into(),
                folder: "Dev".into(),
                created_at: 10,
            },
            Bookmark {
                id: 2,
                title: "News".into(),
                url: "https://news.ycombinator.com".into(),
                folder: "Reading".into(),
                created_at: 20,
            },
            Bookmark {
                id: 3,
                title: "Docs".into(),
                url: "https://docs.rs".into(),
                folder: "dev".into(),
                created_at: 30,
            },
        ];
        let folders = bookmark_folders(&bookmarks);
        assert_eq!(folders[0], DEFAULT_BOOKMARK_FOLDER);
        assert!(folders.contains(&"Dev".to_owned()));
        assert!(folders.contains(&"Reading".to_owned()));
        assert_eq!(normalize_bookmark_folder("   "), DEFAULT_BOOKMARK_FOLDER);
        assert_eq!(normalize_bookmark_folder(" Work "), "Work");
    }

    #[test]
    fn zoom_steps_and_site_keys_behave_consistently() {
        assert!((step_zoom(1.0, 1) - 1.10).abs() < 0.001);
        assert!((step_zoom(1.0, -1) - 0.90).abs() < 0.001);
        assert!((step_zoom(1.5, 0) - 1.0).abs() < 0.001);
        assert!((step_zoom(3.0, 1) - 3.0).abs() < 0.001);
        assert!((step_zoom(0.25, -1) - 0.25).abs() < 0.001);
        assert_eq!(
            site_key_from_url("https://GitHub.com/JustFoura/Crow").as_deref(),
            Some("github.com")
        );
        assert_eq!(
            site_key_from_url("http://localhost:3000/app").as_deref(),
            Some("localhost:3000")
        );
        assert_eq!(site_key_from_url("about:blank"), None);
    }

    #[test]
    fn startup_restore_plan_handles_crash_clean_and_fresh() {
        let tab = SavedTab {
            tab_id: 1,
            url: "https://example.com".into(),
            title: "Example".into(),
            pinned: false,
            folder_id: None,
        };
        let mut crashed = PersistedState::default();
        crashed.clean_exit = false;
        crashed.saved_tabs = vec![tab.clone()];
        assert!(matches!(
            plan_startup_restore(&crashed),
            StartupRestorePlan::CrashPrompt { .. }
        ));

        let mut clean_reopen = PersistedState::default();
        clean_reopen.clean_exit = true;
        clean_reopen.settings.startup_behavior = StartupBehavior::ReopenLastSession;
        clean_reopen.saved_tabs = vec![tab.clone()];
        assert!(matches!(
            plan_startup_restore(&clean_reopen),
            StartupRestorePlan::AutoRestore { .. }
        ));

        let mut clean_fresh = PersistedState::default();
        clean_fresh.clean_exit = true;
        clean_fresh.settings.startup_behavior = StartupBehavior::StartFresh;
        clean_fresh.saved_tabs = vec![tab];
        assert!(matches!(
            plan_startup_restore(&clean_fresh),
            StartupRestorePlan::StartFreshWithOption { .. }
        ));

        let blank_only = PersistedState {
            clean_exit: false,
            saved_tabs: vec![SavedTab {
                tab_id: 1,
                url: "about:blank".into(),
                title: String::new(),
                pinned: false,
                folder_id: None,
            }],
            ..Default::default()
        };
        assert_eq!(plan_startup_restore(&blank_only), StartupRestorePlan::Fresh);
    }

    #[test]
    fn tab_folders_persist_and_old_state_defaults_cleanly() {
        let json = r#"{"saved_tabs":[{"tab_id":1,"url":"https://example.com","title":"Example"}]}"#;
        let old: PersistedState = serde_json::from_str(json).unwrap();
        assert!(old.tab_folders.is_empty());
        assert_eq!(old.saved_tabs[0].folder_id, None);
        assert_eq!(old.next_folder_id, 1);
        assert!(old.last_session_folders.is_empty());

        let mut state = PersistedState::default();
        state.tab_folders = vec![TabFolder {
            id: 3,
            name: "Work".into(),
            collapsed: true,
        }];
        state.saved_tabs = vec![SavedTab {
            tab_id: 2,
            url: "https://www.rust-lang.org".into(),
            title: "Rust".into(),
            pinned: false,
            folder_id: Some(3),
        }];
        state.next_folder_id = 4;
        let encoded = serde_json::to_string(&state).unwrap();
        let decoded: PersistedState = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.tab_folders, state.tab_folders);
        assert_eq!(decoded.saved_tabs, state.saved_tabs);
        assert_eq!(decoded.next_folder_id, 4);
    }

    #[test]
    fn download_filename_sanitization_blocks_traversal_and_dotfiles() {
        assert_eq!(sanitize_download_filename("../../.bashrc"), "bashrc");
        assert_eq!(sanitize_download_filename("C:\\Users\\a\\evil.exe"), "evil.exe");
        assert_eq!(sanitize_download_filename("..."), "download");
        assert_eq!(sanitize_download_filename("report:final?.pdf"), "report_final_.pdf");
    }

    #[test]
    fn effective_permission_respects_site_override_and_defaults() {
        let mut defaults = PermissionDefaults::default();
        defaults.set(SitePermission::Camera, PermissionDecision::Block);
        let mut sites: HashMap<String, HashMap<SitePermission, PermissionDecision>> =
            HashMap::new();
        sites
            .entry("https://meet.example.com".into())
            .or_default()
            .insert(SitePermission::Camera, PermissionDecision::Allow);

        assert_eq!(
            effective_permission("https://meet.example.com", SitePermission::Camera, &sites, &defaults),
            PermissionDecision::Allow
        );
        assert_eq!(
            effective_permission("https://other.example.com", SitePermission::Camera, &sites, &defaults),
            PermissionDecision::Block
        );
        assert_eq!(
            effective_permission("https://other.example.com", SitePermission::Downloads, &sites, &defaults),
            PermissionDecision::Ask
        );
    }
}
