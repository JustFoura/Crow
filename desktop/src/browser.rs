use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex as StdMutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, anyhow};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt, future::join_all};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{
    sync::{RwLock, mpsc, oneshot, watch},
    time::timeout,
};
use tokio_tungstenite::{connect_async_with_config, tungstenite::Message};
use url::Url;

use crate::{
    error_page::{PageLoadError, is_offline_error_code},
    store::{
        CLOUDFLARE_DOH_URL, CookieInfo, CookieKey, DownloadState, SitePermission, data_root,
        downloads_dir,
    },
};

/// Page script that reports whether a tab is producing audio and applies the
/// tab's mute state to media elements and Web Audio contexts. Chromium has no
/// per-tab mute command in the DevTools protocol, so muting is done in page.
const AUDIO_BRIDGE_SCRIPT: &str = include_str!("audio_bridge.js");
const FIND_BRIDGE_SCRIPT: &str = include_str!("find_bridge.js");
const PERMISSION_BRIDGE_SCRIPT: &str = include_str!("permission_bridge.js");

#[derive(Clone, Debug)]
pub struct PermissionPromptEvent {
    pub target_id: String,
    pub request_id: u64,
    pub context_id: i64,
    pub origin: String,
    pub permission: SitePermission,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindMatchCount {
    pub active: usize,
    pub total: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BrowserSnapshot {
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub audible: bool,
    pub muted: bool,
    #[serde(default)]
    pub load_error: Option<PageLoadError>,
}

#[derive(Clone, Debug)]
pub enum DownloadEvent {
    WillBegin {
        guid: String,
        url: String,
        suggested_filename: String,
    },
    Progress {
        guid: String,
        state: DownloadState,
        received_bytes: u64,
        total_bytes: u64,
    },
}

#[derive(Clone)]
pub struct BrowserClient {
    commands: mpsc::Sender<BrowserCommand>,
    google_needs_prime: Arc<AtomicBool>,
    mute_tx: mpsc::UnboundedSender<bool>,
}

struct BrowserCommand {
    method: String,
    params: Value,
    reply: Option<oneshot::Sender<Result<Value, String>>>,
}

pub struct BrowserHost {
    child: StdMutex<Option<Child>>,
    http: reqwest::Client,
    debugger_origin: String,
    downloads_tx: mpsc::UnboundedSender<DownloadEvent>,
    permissions_tx: mpsc::UnboundedSender<PermissionPromptEvent>,
    user_agent: Option<String>,
    user_agent_metadata: Option<Value>,
    google_needs_prime: Arc<AtomicBool>,
    pub doh_active_on_launch: bool,
    pub monitor_logical_size: Option<(u32, u32)>,
    pub download_dir: PathBuf,
    pub staging_download_dir: PathBuf,
    ephemeral_profile: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct ScreencastFrame {
    pub base64_jpeg: Arc<String>,
    pub device_width: f32,
    pub device_height: f32,
}

#[derive(Deserialize)]
struct ScreencastEnvelope {
    params: ScreencastParams,
}

#[derive(Deserialize)]
struct ScreencastParams {
    data: String,
    #[serde(rename = "sessionId")]
    session_id: i64,
    #[serde(default)]
    metadata: ScreencastMetadata,
}

#[derive(Default, Deserialize)]
struct ScreencastMetadata {
    #[serde(rename = "deviceWidth", default)]
    device_width: f32,
    #[serde(rename = "deviceHeight", default)]
    device_height: f32,
}

pub struct BrowserTab {
    pub target_id: String,
    pub window_id: Option<i64>,
    pub chrome_inset: (u32, u32),
    pub client: BrowserClient,
    pub snapshot: Arc<RwLock<BrowserSnapshot>>,
    pub frames: watch::Receiver<Option<ScreencastFrame>>,
}

#[derive(Clone)]
pub struct ActivePage {
    pub client: BrowserClient,
    pub snapshot: Arc<RwLock<BrowserSnapshot>>,
}

impl BrowserTab {
    pub fn active_page(&self) -> ActivePage {
        ActivePage {
            client: self.client.clone(),
            snapshot: self.snapshot.clone(),
        }
    }
}

impl Drop for BrowserHost {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.child.lock()
            && let Some(mut child) = slot.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(dir) = &self.ephemeral_profile {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

impl BrowserClient {
    /// Mute or unmute this tab. The page bridge applies the state to the
    /// current document, and a new-document script keeps it for navigations.
    pub fn set_tab_muted(&self, muted: bool) {
        self.send("Crow.setMuted", json!({ "muted": muted }));
        let _ = self.mute_tx.send(muted);
    }

    pub fn send(&self, method: &str, params: Value) {
        let _ = self.commands.try_send(BrowserCommand {
            method: method.to_owned(),
            params,
            reply: None,
        });
    }

    pub async fn request(&self, method: &str, params: Value) -> Result<Value> {
        if method == "Page.navigate"
            && let Some(url) = params.get("url").and_then(Value::as_str)
            && let Some(plan) = google_search_navigation_plan(
                url,
                self.google_needs_prime.load(Ordering::Relaxed),
            )
        {
            return self.navigate_to_google_search(plan).await;
        }
        self.request_inner(method, params).await
    }

    async fn request_inner(&self, method: &str, params: Value) -> Result<Value> {
        let (reply, response) = oneshot::channel();
        self.commands
            .send(BrowserCommand {
                method: method.to_owned(),
                params,
                reply: Some(reply),
            })
            .await?;
        timeout(Duration::from_secs(10), response)
            .await
            .context("Timed out waiting for Chromium")?
            .map_err(|_| anyhow!("Chromium connection closed"))?
            .map_err(anyhow::Error::msg)
    }

    pub async fn capture_frame(&self) -> Option<Vec<u8>> {
        let result = self
            .request(
                "Page.captureScreenshot",
                json!({
                    "format": "jpeg",
                    "quality": 82,
                    "fromSurface": true
                }),
            )
            .await
            .ok()?;
        let data = result.get("data").and_then(Value::as_str)?;
        STANDARD.decode(data).ok()
    }

    pub async fn get_cookies(&self, urls: Vec<String>) -> Result<Vec<CookieInfo>> {
        let result = self
            .request("Network.getCookies", json!({ "urls": urls }))
            .await?;
        Ok(parse_cookies(&result))
    }

    pub async fn get_all_cookies(&self) -> Result<Vec<CookieInfo>> {
        let result = match self.request("Storage.getCookies", json!({})).await {
            Ok(value) => value,
            Err(_) => self.request("Network.getAllCookies", json!({})).await?,
        };
        Ok(parse_cookies(&result))
    }

    pub async fn delete_cookie(&self, key: &CookieKey) -> Result<()> {
        self.request(
            "Network.deleteCookies",
            json!({
                "name": key.name,
                "domain": key.domain,
                "path": key.path,
            }),
        )
        .await?;
        Ok(())
    }

    pub async fn clear_all_cookies(&self) -> Result<()> {
        self.request("Network.clearBrowserCookies", json!({})).await?;
        Ok(())
    }

    /// Clears local storage, IndexedDB, cache storage, service workers and
    /// other site-scoped storage for each supplied HTTP(S) origin.
    pub async fn clear_site_data_for_origins(&self, origins: &[String]) -> Result<()> {
        let mut unique = HashSet::new();
        let origins: Vec<&String> = origins
            .iter()
            .filter(|origin| unique.insert(origin.as_str()))
            .collect();
        let requests = origins.into_iter().map(|origin| {
            self.request(
                "Storage.clearDataForOrigin",
                json!({ "origin": origin, "storageTypes": "all" }),
            )
        });
        let mut first_error = None;
        for result in join_all(requests).await {
            if let Err(error) = result
                && first_error.is_none()
            {
                first_error = Some(error);
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Clears cookies, cache, and site storage for the supplied origins plus
    /// every domain that currently has a cookie.
    pub async fn clear_cookies_and_site_data(&self, origins: &[String]) -> Result<()> {
        let mut origins: HashSet<String> = origins.iter().cloned().collect();
        if let Ok(cookies) = self.get_all_cookies().await {
            for cookie in cookies {
                append_cookie_domain_origins(&mut origins, &cookie.domain);
            }
        }
        let origins: Vec<String> = origins.into_iter().collect();
        let site_result = self.clear_site_data_for_origins(&origins).await;
        let cache_result = self
            .request("Network.clearBrowserCache", json!({}))
            .await
            .map(|_| ());
        let cookie_result = self.clear_all_cookies().await;
        site_result?;
        cache_result?;
        cookie_result
    }

    pub async fn cancel_download(&self, guid: &str) -> Result<()> {
        self.request("Browser.cancelDownload", json!({ "guid": guid }))
            .await?;
        Ok(())
    }

    pub async fn set_site_permission(
        &self,
        origin: &str,
        permission: SitePermission,
        setting: &str,
    ) -> Result<()> {
        let Some(name) = permission.cdp_permission_name() else {
            return Ok(());
        };
        self.request(
            "Browser.setPermission",
            json!({
                "origin": origin,
                "permission": { "name": name },
                "setting": setting
            }),
        )
        .await?;
        Ok(())
    }

    pub async fn resolve_permission_request(
        &self,
        request_id: u64,
        context_id: i64,
        granted: bool,
    ) {
        let mut params = json!({
            "expression": format!(
                "window.__crowPermissionBridge && window.__crowPermissionBridge.resolve({request_id}, {granted})"
            ),
            "returnByValue": true
        });
        if context_id > 0 {
            params["contextId"] = json!(context_id);
        }
        let _ = self.request("Runtime.evaluate", params).await;
    }

    pub async fn print_to_pdf(&self) -> Result<Vec<u8>> {
        let result = self
            .request(
                "Page.printToPDF",
                json!({
                    "printBackground": true,
                    "preferCSSPageSize": true,
                    "transferMode": "ReturnAsBase64"
                }),
            )
            .await?;
        let data = result
            .get("data")
            .and_then(Value::as_str)
            .context("Chromium returned no PDF data")?;
        STANDARD.decode(data).context("Invalid base64 PDF data")
    }

    pub async fn find_in_page(&self, query: &str) -> Result<FindMatchCount> {
        let query_json = serde_json::to_string(query)?;
        let expression = format!(
            "{FIND_BRIDGE_SCRIPT}\nwindow.__crowFind ? window.__crowFind.search({query_json}) : {{total:0,active:0}}"
        );
        self.eval_find_count(&expression).await
    }

    pub async fn find_step(&self, delta: i32) -> Result<FindMatchCount> {
        let expression = format!(
            "{FIND_BRIDGE_SCRIPT}\nwindow.__crowFind ? window.__crowFind.step({delta}) : {{total:0,active:0}}"
        );
        self.eval_find_count(&expression).await
    }

    pub async fn find_clear(&self) -> Result<()> {
        let expression = "window.__crowFind && window.__crowFind.clear()";
        let _ = self
            .request(
                "Runtime.evaluate",
                json!({ "expression": expression, "returnByValue": true }),
            )
            .await?;
        Ok(())
    }

    async fn eval_find_count(&self, expression: &str) -> Result<FindMatchCount> {
        let result = self
            .request(
                "Runtime.evaluate",
                json!({ "expression": expression, "returnByValue": true }),
            )
            .await?;
        let value = result.pointer("/result/value");
        let total = value
            .and_then(|v| v.get("total"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let active = value
            .and_then(|v| v.get("active"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        Ok(FindMatchCount { active, total })
    }

    async fn navigate_to_google_search(&self, plan: GoogleSearchPlan) -> Result<Value> {
        let _ = clear_google_search_cookies(self).await;
        self.google_needs_prime.store(true, Ordering::Relaxed);
        if self
            .request_inner("Page.navigate", json!({ "url": plan.home }))
            .await
            .is_ok()
        {
            let _ = self.wait_for_google_home(&plan.home).await;
        }
        self.google_needs_prime.store(false, Ordering::Relaxed);
        self.request_inner("Page.navigate", json!({ "url": plan.search }))
            .await
    }

    async fn wait_for_google_home(&self, home: &str) -> Result<()> {
        let home_url = Url::parse(home)?;
        let home_host = home_url.host_str().unwrap_or_default().to_owned();
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let probe = self
                .request_inner(
                    "Runtime.evaluate",
                    json!({
                        "expression": "JSON.stringify({url: location.href, ready: document.readyState})",
                        "returnByValue": true
                    }),
                )
                .await;
            let Ok(probe) = probe else { continue };
            let raw = probe.pointer("/result/value").and_then(Value::as_str);
            let Some(info) = raw.and_then(|raw| serde_json::from_str::<Value>(raw).ok()) else {
                continue;
            };
            let current = info.get("url").and_then(Value::as_str).unwrap_or_default();
            let ready = info.get("ready").and_then(Value::as_str).unwrap_or_default();
            let on_home = Url::parse(current).ok().is_some_and(|url| {
                url.host_str() == Some(home_host.as_str()) && url.path() == "/"
            });
            if on_home && ready == "complete" {
                // Let the homepage script finish setting its cookies.
                tokio::time::sleep(Duration::from_millis(450)).await;
                return Ok(());
            }
        }
        Err(anyhow!("Google homepage did not finish loading in time"))
    }
}

struct GoogleSearchPlan {
    home: String,
    search: String,
}

fn google_search_navigation_plan(raw_url: &str, needs_prime: bool) -> Option<GoogleSearchPlan> {
    let url = Url::parse(raw_url).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    let is_google = host == "google.com"
        || host.starts_with("google.")
        || host.starts_with("www.google.");
    if !is_google {
        return None;
    }
    let scheme = url.scheme();
    if url.path().starts_with("/sorry") {
        let continue_url = url
            .query_pairs()
            .find(|(key, _)| key == "continue")
            .map(|(_, value)| value.into_owned())?;
        let search = Url::parse(&continue_url).ok()?;
        let search_host = search.host_str()?.to_ascii_lowercase();
        let search_is_google = search_host == "google.com"
            || search_host.starts_with("google.")
            || search_host.starts_with("www.google.");
        if !search_is_google {
            return None;
        }
        return Some(GoogleSearchPlan {
            home: format!("{scheme}://{search_host}/"),
            search: strip_query_param(search, "sei").to_string(),
        });
    }
    if !needs_prime || (url.path() != "/search" && url.path() != "/webhp") {
        return None;
    }
    Some(GoogleSearchPlan {
        home: format!("{scheme}://{host}/"),
        search: strip_query_param(url, "sei").to_string(),
    })
}

fn strip_query_param(mut url: Url, name: &str) -> Url {
    let kept: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(key, _)| key != name)
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    url.set_query(None);
    if !kept.is_empty() {
        let mut pairs = url.query_pairs_mut();
        for (key, value) in kept {
            pairs.append_pair(&key, &value);
        }
    }
    url
}

async fn fetch_all_cookies(client: &BrowserClient) -> Result<Vec<CookieInfo>> {
    let result = match client.request_inner("Storage.getCookies", json!({})).await {
        Ok(value) => value,
        Err(_) => client
            .request_inner("Network.getAllCookies", json!({}))
            .await?,
    };
    Ok(parse_cookies(&result))
}

async fn clear_google_search_cookies(client: &BrowserClient) -> Result<()> {
    let cookies = fetch_all_cookies(client).await?;
    for cookie in cookies {
        if cookie.domain.contains("google.")
            && matches!(
                cookie.name.as_str(),
                "NID" | "AEC" | "SNID" | "GOOGLE_ABUSE_EXEMPTION"
            )
        {
            let _ = client
                .request_inner(
                    "Network.deleteCookies",
                    json!({
                        "name": cookie.name,
                        "domain": cookie.domain,
                        "path": cookie.path,
                    }),
                )
                .await;
        }
    }
    Ok(())
}

async fn prepare_google_search(client: &BrowserClient) -> Result<bool> {
    let cookies = fetch_all_cookies(client).await?;
    let google: Vec<&CookieInfo> = cookies
        .iter()
        .filter(|cookie| cookie.domain.contains("google."))
        .collect();
    let has_google_com_nid = google.iter().any(|cookie| {
        cookie.name == "NID" && cookie.domain.ends_with("google.com")
    });
    let flagged = google
        .iter()
        .any(|cookie| cookie.name == "GOOGLE_ABUSE_EXEMPTION" || cookie.name == "SNID");
    if has_google_com_nid && !flagged {
        return Ok(false);
    }
    clear_google_search_cookies(client).await?;
    Ok(true)
}

fn parse_cookies(value: &Value) -> Vec<CookieInfo> {
    value
        .get("cookies")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let name = item.get("name")?.as_str()?.to_owned();
                    let domain = item.get("domain")?.as_str()?.to_owned();
                    let path = item
                        .get("path")
                        .and_then(Value::as_str)
                        .unwrap_or("/")
                        .to_owned();
                    Some(CookieInfo {
                        name,
                        domain,
                        path,
                        secure: item.get("secure").and_then(Value::as_bool).unwrap_or(false),
                        http_only: item
                            .get("httpOnly")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        session: item
                            .get("session")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

impl BrowserHost {
    fn base(
        debugger_origin: String,
        child: Option<Child>,
        doh_active_on_launch: bool,
        ephemeral_profile: Option<PathBuf>,
    ) -> (Self, mpsc::UnboundedReceiver<PermissionPromptEvent>) {
        let download_dir = downloads_dir();
        let _ = std::fs::create_dir_all(&download_dir);
        let staging_download_dir = data_root()
            .map(|root| root.join("DownloadsStaging"))
            .unwrap_or_else(|_| std::env::temp_dir().join("crow-downloads-staging"));
        let _ = std::fs::create_dir_all(&staging_download_dir);
        let _ = harden_profile_dir(&staging_download_dir);
        let (downloads_tx, _) = mpsc::unbounded_channel();
        let (permissions_tx, permissions_rx) = mpsc::unbounded_channel();
        let (display_scale, display_size) = detect_display_geometry();
        let monitor_logical_size = display_size.map(|(w, h)| {
            (
                ((w as f64) / display_scale).round().max(800.0) as u32,
                ((h as f64) / display_scale).round().max(600.0) as u32,
            )
        });
        let host = Self {
            child: StdMutex::new(child),
            http: reqwest::Client::new(),
            debugger_origin,
            downloads_tx,
            permissions_tx,
            user_agent: None,
            user_agent_metadata: None,
            google_needs_prime: Arc::new(AtomicBool::new(false)),
            doh_active_on_launch,
            monitor_logical_size,
            download_dir,
            staging_download_dir,
            ephemeral_profile,
        };
        (host, permissions_rx)
    }

    pub fn sweep_staging_downloads(&self) {
        let Ok(entries) = std::fs::read_dir(&self.staging_download_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let _ = std::fs::remove_file(entry.path());
        }
    }

    pub fn cleanup_ephemeral_profile(&self) {
        if let Some(dir) = &self.ephemeral_profile {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    pub fn origin(&self) -> &str {
        &self.debugger_origin
    }

    pub fn chromium_pid(&self) -> Option<u32> {
        self.child.lock().ok().and_then(|slot| slot.as_ref().map(Child::id))
    }

    /// Give up ownership of the Chromium child so this process can exit while
    /// another Crow window keeps using it.
    pub fn release_child(&self) {
        if let Ok(mut slot) = self.child.lock() {
            let _ = slot.take();
        }
    }

    pub fn kill_child(&self) {
        if let Ok(mut slot) = self.child.lock()
            && let Some(mut child) = slot.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub async fn launch(
        doh_enabled: bool,
    ) -> Result<(
        Self,
        BrowserTab,
        mpsc::UnboundedReceiver<DownloadEvent>,
        mpsc::UnboundedReceiver<PermissionPromptEvent>,
    )> {
        Self::launch_with_profile(doh_enabled, None).await
    }

    /// Launches a dedicated headless Chromium with a fresh ephemeral profile
    /// directory that is deleted when the private window closes.
    pub async fn launch_private(
        doh_enabled: bool,
    ) -> Result<(
        Self,
        BrowserTab,
        mpsc::UnboundedReceiver<DownloadEvent>,
        mpsc::UnboundedReceiver<PermissionPromptEvent>,
    )> {
        let root = private_profiles_root()?;
        let profile = create_private_profile_dir(&root, std::process::id())?;
        Self::launch_with_profile(doh_enabled, Some(profile)).await
    }

    async fn launch_with_profile(
        doh_enabled: bool,
        ephemeral_profile: Option<PathBuf>,
    ) -> Result<(
        Self,
        BrowserTab,
        mpsc::UnboundedReceiver<DownloadEvent>,
        mpsc::UnboundedReceiver<PermissionPromptEvent>,
    )> {
        let executable = chromium_executable().context(
            "Chromium was not found. Install Chromium or set CROW_CHROMIUM to its executable.",
        )?;
        let is_private = ephemeral_profile.is_some();
        let profile = match &ephemeral_profile {
            Some(dir) => dir.clone(),
            None => profile_path()?,
        };
        std::fs::create_dir_all(&profile)?;
        harden_profile_dir(&profile)?;
        let active_port = profile.join("DevToolsActivePort");
        let previous_active_port = std::fs::read_to_string(&active_port).ok();

        let mut command = Command::new(&executable);
        command.args([
            "--headless=new",
            "--remote-debugging-port=0",
            "--no-first-run",
            "--disable-background-networking",
            "--disable-dev-shm-usage",
            // Headless Chromium disables the GPU by default, which makes video,
            // scrolling and page painting noticeably slower.
            "--enable-gpu",
            // Headless Chromium's GPU video-decode path fails on some Linux GPUs
            // (PIPELINE_ERROR_DECODE), which stalls YouTube playback. Software
            // decode keeps video smooth while the GPU still composites the page.
            "--disable-accelerated-video-decode",
            // Headless Chromium reports (hover: none) and (pointer: none) by default,
            // causing responsive web apps (e.g. YouTube Music) to hide desktop controls.
            "--blink-settings=primaryPointerType=4,availablePointerTypes=4,primaryHoverType=2,availableHoverTypes=2",
            // Headless Chromium exposes navigator.webdriver = true, which sites
            // such as Google treat as automated traffic.
            "--disable-blink-features=AutomationControlled",
            // Keep form autofill telemetry off while preserving local keyring logins.
            "--disable-features=AutofillServerCommunication",
        ]);
        // Match the display's native pixel ratio and virtual screen size so
        // Chromium's headless window can grow/shrink freely (e.g. toggling the
        // sidebar or maximizing) without hitting the default 800x600 screen cap.
        let (display_scale, display_size) = detect_display_geometry();
        if display_scale > 1.001 {
            command.arg(format!("--force-device-scale-factor={display_scale:.3}"));
        }
        if let Some((screen_w, screen_h)) = display_size {
            command.arg(format!("--screen-info={{{screen_w}x{screen_h}}}"));
        }
        // Match Brave/Chromium's OS keyring encryption for regular Chromium profiles,
        // while keeping private windows completely detached from the OS keyring.
        #[cfg(target_os = "linux")]
        if is_private {
            command.arg("--password-store=basic");
        } else if std::env::var_os("CROW_EPHEMERAL_STORAGE")
            .is_none_or(|v| v == "0" || v.is_empty())
        {
            command.arg("--password-store=gnome-libsecret");
        }
        // Encrypted-only Cloudflare Firefox DoH resolver when explicitly enabled.
        if doh_enabled {
            command.arg("--dns-over-https-mode=secure");
            command.arg(format!("--dns-over-https-templates={CLOUDFLARE_DOH_URL}"));
        }
        let child = command
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg("about:blank")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("Failed to start Chromium at {}", executable.display()))?;

        let (downloads_tx, downloads_rx) = mpsc::unbounded_channel();
        let (mut host, permissions_rx) =
            Self::base(String::new(), Some(child), doh_enabled, ephemeral_profile);
        host.downloads_tx = downloads_tx;
        let mut port = None;
        for _ in 0..100 {
            if let Some(status) = host
                .child
                .lock()
                .map_err(|_| anyhow!("Chromium process lock was poisoned"))?
                .as_mut()
                .context("Chromium process handle missing")?
                .try_wait()?
            {
                return Err(anyhow!("Chromium exited during startup ({status})"));
            }
            if let Ok(contents) = tokio::fs::read_to_string(&active_port).await {
                if previous_active_port.as_deref() != Some(contents.as_str()) {
                    port = contents
                        .lines()
                        .next()
                        .and_then(|line| line.parse::<u16>().ok());
                    if port.is_some() {
                        break;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let port = port.context("Chromium did not open its DevTools endpoint in time")?;
        // Do not leave the debugging port in a predictable profile file for
        // the rest of the session.
        let _ = tokio::fs::remove_file(&active_port).await;
        host.debugger_origin = format!("http://127.0.0.1:{port}");
        host.configure_from_version().await?;
        let targets: Vec<Value> = host
            .http
            .get(format!("{}/json/list", host.debugger_origin))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let initial_target = targets
            .iter()
            .find(|target| {
                target.get("type").and_then(Value::as_str) == Some("page")
                    && target.get("url").and_then(Value::as_str) == Some("about:blank")
            })
            .or_else(|| {
                targets
                    .iter()
                    .find(|target| target.get("type").and_then(Value::as_str) == Some("page"))
            });
        let tab = if let Some(target) = initial_target {
            host.connect_target(target).await?
        } else {
            host.new_tab().await?
        };
        // Enable download events globally for this browser instance.
        host.enable_download_events(&tab.client).await;
        // Old sessions could keep Google's flagged cookies after the bot signals
        // were fixed. Reset them; the first Google search will refresh them via
        // the homepage first.
        if let Ok(needs_prime) = prepare_google_search(&tab.client).await {
            host.google_needs_prime
                .store(needs_prime, Ordering::Relaxed);
        }
        Ok((host, tab, downloads_rx, permissions_rx))
    }

    /// Attach to a Chromium instance already running for another Crow window.
    pub async fn attach(
        debugger_origin: String,
        doh_active_on_launch: bool,
    ) -> Result<(
        Self,
        mpsc::UnboundedReceiver<DownloadEvent>,
        mpsc::UnboundedReceiver<PermissionPromptEvent>,
    )> {
        let (downloads_tx, downloads_rx) = mpsc::unbounded_channel();
        let (mut host, permissions_rx) =
            Self::base(debugger_origin, None, doh_active_on_launch, None);
        host.downloads_tx = downloads_tx;
        host.configure_from_version().await?;
        Ok((host, downloads_rx, permissions_rx))
    }

    async fn configure_from_version(&mut self) -> Result<()> {
        // Headless Chromium identifies itself as "HeadlessChrome", which makes sites
        // such as Google block searches as automated traffic. Present the same
        // user agent and client hints as regular Chromium instead.
        let version: Value = self
            .http
            .get(format!("{}/json/version", self.debugger_origin))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        self.user_agent = version
            .get("User-Agent")
            .and_then(Value::as_str)
            .map(|agent| agent.replace("HeadlessChrome/", "Chrome/"));
        let full_version = version
            .get("Browser")
            .and_then(Value::as_str)
            .and_then(|browser| browser.split('/').nth(1))
            .unwrap_or_default();
        let major_version = full_version.split('.').next().unwrap_or_default();
        if !full_version.is_empty() {
            let (platform, architecture) = if cfg!(target_os = "macos") {
                ("macOS", if cfg!(target_arch = "aarch64") { "arm" } else { "x86" })
            } else if cfg!(target_os = "windows") {
                ("Windows", if cfg!(target_arch = "aarch64") { "arm" } else { "x86" })
            } else {
                ("Linux", if cfg!(target_arch = "aarch64") { "arm" } else { "x86" })
            };
            let bitness = if cfg!(target_pointer_width = "32") { "32" } else { "64" };
            self.user_agent_metadata = Some(json!({
                "brands": [
                    { "brand": "Chromium", "version": major_version },
                    { "brand": "Not/A)Brand", "version": "8" }
                ],
                "fullVersionList": [
                    { "brand": "Chromium", "version": full_version },
                    { "brand": "Not/A)Brand", "version": "8.0.0.0" }
                ],
                "platform": platform,
                "platformVersion": "",
                "architecture": architecture,
                "model": "",
                "mobile": false,
                "bitness": bitness,
                "wow64": false
            }));
        }
        Ok(())
    }

    async fn enable_download_events(&self, client: &BrowserClient) {
        // Stage downloads by GUID inside a private 0700 staging directory so
        // untrusted sites can never silently drop files into ~/Downloads before
        // the user confirms the download prompt.
        let _ = client
            .request(
                "Browser.setDownloadBehavior",
                json!({
                    "behavior": "allowAndName",
                    "downloadPath": self.staging_download_dir.to_string_lossy(),
                    "eventsEnabled": true
                }),
            )
            .await;
    }

    /// Connect to an existing Chromium tab by target ID so it can move between
    /// Crow windows without losing page state or history.
    pub async fn attach_tab(&self, target_id: &str) -> Result<BrowserTab> {
        let targets: Vec<Value> = self
            .http
            .get(format!("{}/json/list", self.debugger_origin))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let target = targets
            .iter()
            .find(|target| {
                target.get("type").and_then(Value::as_str) == Some("page")
                    && target.get("id").and_then(Value::as_str) == Some(target_id)
            })
            .with_context(|| format!("Tab {target_id} is no longer available"))?;
        let tab = self.connect_target(target).await?;
        self.enable_download_events(&tab.client).await;
        let _ = tab.client.request("Page.bringToFront", json!({})).await;
        Ok(tab)
    }

    pub async fn new_tab(&self) -> Result<BrowserTab> {
        let target: Value = self
            .http
            .put(format!("{}/json/new?about:blank", self.debugger_origin))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        match self.connect_target(&target).await {
            Ok(tab) => Ok(tab),
            Err(error) => {
                if let Some(target_id) = target.get("id").and_then(Value::as_str) {
                    let _ = self.close_tab(target_id).await;
                }
                Err(error)
            }
        }
    }

    pub async fn close_tab(&self, target_id: &str) -> Result<()> {
        self.http
            .get(format!("{}/json/close/{target_id}", self.debugger_origin))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    async fn connect_target(&self, target: &Value) -> Result<BrowserTab> {
        let target_id = target
            .get("id")
            .and_then(Value::as_str)
            .context("Chromium returned no target ID")?
            .to_owned();
        let websocket_url = target
            .get("webSocketDebuggerUrl")
            .and_then(Value::as_str)
            .context("Chromium returned no DevTools WebSocket URL")?;
        let (socket, _) = connect_async_with_config(websocket_url, None, true)
            .await
            .context("Could not connect to Chromium DevTools")?;
        let (command_tx, command_rx) = mpsc::channel(256);
        let (frame_tx, frame_rx) = watch::channel(None);
        let (mute_tx, mut mute_rx) = mpsc::unbounded_channel::<bool>();
        let snapshot = Arc::new(RwLock::new(BrowserSnapshot {
            url: target
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("about:blank")
                .into(),
            title: target
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .into(),
            ..Default::default()
        }));
        let client = BrowserClient {
            commands: command_tx,
            google_needs_prime: self.google_needs_prime.clone(),
            mute_tx,
        };
        tokio::spawn(run_cdp(
            target_id.clone(),
            socket,
            command_rx,
            frame_tx,
            snapshot.clone(),
            self.downloads_tx.clone(),
            self.permissions_tx.clone(),
        ));
        let script_client = client.clone();
        tokio::spawn(async move {
            let mut script_id: Option<String> = None;
            while let Some(muted) = mute_rx.recv().await {
                if let Some(identifier) = script_id.take() {
                    let _ = script_client
                        .request(
                            "Page.removeScriptToEvaluateOnNewDocument",
                            json!({ "identifier": identifier }),
                        )
                        .await;
                }
                let source = format!(
                    "window.__crowTabMuted = {muted}; window.__crowAudioBridge && window.__crowAudioBridge.setMuted({muted});"
                );
                if let Ok(result) = script_client
                    .request(
                        "Page.addScriptToEvaluateOnNewDocument",
                        json!({ "source": source }),
                    )
                    .await
                {
                    script_id = result
                        .get("identifier")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                }
            }
        });
        if let Some(user_agent) = &self.user_agent {
            let mut params = json!({ "userAgent": user_agent });
            if let Some(metadata) = &self.user_agent_metadata {
                params["userAgentMetadata"] = metadata.clone();
            }
            client
                .request("Emulation.setUserAgentOverride", params)
                .await?;
        }
        client.request("Page.enable", json!({})).await?;
        client.request("Runtime.enable", json!({})).await?;
        let _ = client.request("Network.enable", json!({})).await;
        // Audio reporting and site permission prompts use bindings back to this tab.
        let _ = client
            .request("Runtime.addBinding", json!({ "name": "__crowAudioReport" }))
            .await;
        let _ = client
            .request(
                "Runtime.addBinding",
                json!({ "name": "__crowPermissionRequest" }),
            )
            .await;
        let _ = client
            .request(
                "Page.addScriptToEvaluateOnNewDocument",
                json!({ "source": AUDIO_BRIDGE_SCRIPT }),
            )
            .await;
        let _ = client
            .request(
                "Page.addScriptToEvaluateOnNewDocument",
                json!({ "source": PERMISSION_BRIDGE_SCRIPT }),
            )
            .await;
        let _ = client
            .request(
                "Runtime.evaluate",
                json!({ "expression": AUDIO_BRIDGE_SCRIPT, "returnByValue": true }),
            )
            .await;
        let _ = client
            .request(
                "Runtime.evaluate",
                json!({ "expression": PERMISSION_BRIDGE_SCRIPT, "returnByValue": true }),
            )
            .await;
        let window_id = client
            .request(
                "Browser.getWindowForTarget",
                json!({ "targetId": target_id }),
            )
            .await
            .ok()
            .and_then(|v| v.get("windowId").and_then(Value::as_i64));
        let chrome_inset = client
            .request(
                "Runtime.evaluate",
                json!({
                    "expression": "({w: Math.max(0, Math.round(window.outerWidth - window.innerWidth)), h: Math.max(0, Math.round(window.outerHeight - window.innerHeight))})",
                    "returnByValue": true
                }),
            )
            .await
            .ok()
            .and_then(|v| {
                let obj = v.pointer("/result/value")?;
                let w = obj.get("w").and_then(Value::as_u64).unwrap_or(0) as u32;
                let h = obj.get("h").and_then(Value::as_u64).unwrap_or(0) as u32;
                Some((w.min(200), h.min(240)))
            })
            .unwrap_or((0, 87));
        // Do not set an initial metrics override here; draw_page sets bounds
        // and metrics once the real viewport is known.
        Ok(BrowserTab {
            target_id,
            window_id,
            chrome_inset,
            client,
            snapshot,
            frames: frame_rx,
        })
    }
}

async fn run_cdp(
    target_id: String,
    socket: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    mut commands: mpsc::Receiver<BrowserCommand>,
    frames: watch::Sender<Option<ScreencastFrame>>,
    snapshot: Arc<RwLock<BrowserSnapshot>>,
    downloads: mpsc::UnboundedSender<DownloadEvent>,
    permissions: mpsc::UnboundedSender<PermissionPromptEvent>,
) {
    let (mut writer, mut reader) = socket.split();
    let mut next_id = 1_u64;
    let mut pending: HashMap<u64, oneshot::Sender<Result<Value, String>>> = HashMap::new();
    let mut title_request_id = None;
    let mut audio_reports: HashMap<i64, bool> = HashMap::new();
    let mut audio_contexts: Vec<i64> = Vec::new();
    let mut tab_muted: Option<bool> = None;
    let mut main_frame_id: Option<String> = None;
    let mut main_doc_request: Option<(String, String)> = None;
    let mut last_requested_url: Option<String> = None;
    let mut pending_nav_urls: HashMap<u64, String> = HashMap::new();
    loop {
        tokio::select! {
            message = reader.next() => {
                let Some(Ok(message)) = message else { break; };
                let text = match message { Message::Text(text) => text.to_string(), Message::Binary(data) => String::from_utf8_lossy(&data).into_owned(), _ => continue };
                // Fast-path typed deserialization for high-frequency 60Hz screencast frames:
                // skips building a generic 250KB+ serde_json::Value DOM and avoids copying the base64 payload.
                if text.starts_with("{\"method\":\"Page.screencastFrame\"")
                    && let Ok(env) = serde_json::from_str::<ScreencastEnvelope>(&text)
                {
                    let _ = frames.send(Some(ScreencastFrame {
                        base64_jpeg: Arc::new(env.params.data),
                        device_width: env.params.metadata.device_width,
                        device_height: env.params.metadata.device_height,
                    }));
                    let id = next_id;
                    next_id += 1;
                    let ack = format!(
                        "{{\"id\":{id},\"method\":\"Page.screencastFrameAck\",\"params\":{{\"sessionId\":{}}}}}",
                        env.params.session_id
                    );
                    if writer.send(Message::Text(ack.into())).await.is_err() {
                        break;
                    }
                    continue;
                }
                let Ok(value) = serde_json::from_str::<Value>(&text) else { continue; };
                if let Some(id) = value.get("id").and_then(Value::as_u64) {
                    if title_request_id == Some(id) {
                        title_request_id = None;
                        if let Some(result) = value.pointer("/result/result/value") {
                            let mut state = snapshot.write().await;
                            state.title = result.get("title").and_then(Value::as_str).unwrap_or_default().to_owned();
                            if let Some(url) = result.get("url").and_then(Value::as_str) { state.url = url.to_owned(); }
                        }
                    }
                    if let Some(nav_url) = pending_nav_urls.remove(&id) {
                        if let Some(error_text) = value
                            .pointer("/result/errorText")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty() && !s.contains("ERR_ABORTED"))
                        {
                            let mut state = snapshot.write().await;
                            state.url = nav_url.clone();
                            state.loading = false;
                            state.load_error = Some(PageLoadError {
                                url: nav_url,
                                error_code: error_text.to_owned(),
                                is_offline: is_offline_error_code(error_text),
                            });
                        }
                    }
                    if let Some(reply) = pending.remove(&id) {
                        if let Some(error) = value.get("error") { let _ = reply.send(Err(error.to_string())); }
                        else { let _ = reply.send(Ok(value.get("result").cloned().unwrap_or(Value::Null))); }
                    }
                    continue;
                }
                let method = value.get("method").and_then(Value::as_str);
                if method == Some("Page.screencastFrame")
                    && let Some(params) = value.get("params")
                    && let (Some(data), Some(session_id)) = (
                        params.get("data").and_then(Value::as_str),
                        params.get("sessionId").and_then(Value::as_i64),
                    )
                {
                    let device_width = params
                        .pointer("/metadata/deviceWidth")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0) as f32;
                    let device_height = params
                        .pointer("/metadata/deviceHeight")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0) as f32;
                    let _ = frames.send(Some(ScreencastFrame {
                        base64_jpeg: Arc::new(data.to_owned()),
                        device_width,
                        device_height,
                    }));
                    let id = next_id;
                    next_id += 1;
                    let ack = json!({"id":id,"method":"Page.screencastFrameAck","params":{"sessionId":session_id}});
                    if writer.send(Message::Text(ack.to_string().into())).await.is_err() {
                        break;
                    }
                } else if method == Some("Runtime.bindingCalled") {
                    let binding_name = value.pointer("/params/name").and_then(Value::as_str);
                    if binding_name == Some("__crowPermissionRequest")
                        && let Some(payload) =
                            value.pointer("/params/payload").and_then(Value::as_str)
                        && let Ok(req) = serde_json::from_str::<Value>(payload)
                        && let (Some(request_id), Some(kind_str)) = (
                            req.get("id").and_then(Value::as_u64),
                            req.get("kind").and_then(Value::as_str),
                        )
                        && let Some(permission) = SitePermission::from_bridge_name(kind_str)
                    {
                        let context_id = value
                            .pointer("/params/executionContextId")
                            .and_then(Value::as_i64)
                            .unwrap_or(0);
                        let raw_origin = req
                            .get("origin")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        let origin = if raw_origin.starts_with("http://")
                            || raw_origin.starts_with("https://")
                        {
                            raw_origin.to_owned()
                        } else {
                            let snap_url = snapshot.read().await.url.clone();
                            origin_from_url(&snap_url).unwrap_or_default()
                        };
                        if !origin.is_empty() {
                            let _ = permissions.send(PermissionPromptEvent {
                                target_id: target_id.clone(),
                                request_id,
                                context_id,
                                origin,
                                permission,
                            });
                        }
                    } else if binding_name == Some("__crowAudioReport") {
                        let context_id = value
                            .pointer("/params/executionContextId")
                            .and_then(Value::as_i64)
                            .unwrap_or(0);
                        if let Some(payload) =
                            value.pointer("/params/payload").and_then(Value::as_str)
                        {
                            if let Ok(report) = serde_json::from_str::<Value>(payload) {
                                let audible = report
                                    .get("audible")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false);
                                let muted = report
                                    .get("muted")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false);
                                if !audio_contexts.contains(&context_id) {
                                    audio_contexts.push(context_id);
                                }
                                audio_reports.insert(context_id, audible);
                                if tab_muted.is_none() {
                                    tab_muted = Some(muted);
                                }
                                let target_muted = tab_muted;
                                {
                                    let mut state = snapshot.write().await;
                                    state.audible = audio_reports.values().any(|a| *a);
                                    state.muted = target_muted.unwrap_or(muted);
                                }
                                if let Some(target_muted) = target_muted
                                    && muted != target_muted
                                {
                                    let id = next_id;
                                    next_id += 1;
                                    let request = json!({
                                        "id": id,
                                        "method": "Runtime.evaluate",
                                        "params": {
                                            "expression": format!(
                                                "window.__crowAudioBridge && window.__crowAudioBridge.setMuted({target_muted})"
                                            ),
                                            "contextId": context_id,
                                            "returnByValue": true
                                        }
                                    });
                                    let _ = writer.send(Message::Text(request.to_string().into())).await;
                                }
                            }
                        }
                    }
                } else if method == Some("Runtime.executionContextDestroyed") {
                    if let Some(context_id) = value
                        .pointer("/params/executionContextId")
                        .and_then(Value::as_i64)
                    {
                        audio_reports.remove(&context_id);
                        audio_contexts.retain(|id| *id != context_id);
                        snapshot.write().await.audible = audio_reports.values().any(|a| *a);
                    }
                } else if method == Some("Runtime.executionContextsCleared") {
                    audio_reports.clear();
                    audio_contexts.clear();
                    snapshot.write().await.audible = false;
                } else if method == Some("Network.requestWillBeSent") {
                    if let Some(params) = value.get("params") {
                        let req_type = params.get("type").and_then(Value::as_str);
                        let frame_id = params.get("frameId").and_then(Value::as_str);
                        let is_main = main_frame_id.as_deref().is_none_or(|id| frame_id == Some(id));
                        if req_type == Some("Document")
                            && is_main
                            && let (Some(req_id), Some(url)) = (
                                params.get("requestId").and_then(Value::as_str),
                                params.pointer("/request/url").and_then(Value::as_str),
                            )
                        {
                            main_doc_request = Some((req_id.to_owned(), url.to_owned()));
                            last_requested_url = Some(url.to_owned());
                        }
                    }
                } else if method == Some("Network.loadingFailed") {
                    if let Some(params) = value.get("params") {
                        let req_id = params.get("requestId").and_then(Value::as_str);
                        let canceled = params
                            .get("canceled")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let error_text = params
                            .get("errorText")
                            .and_then(Value::as_str)
                            .unwrap_or("net::ERR_FAILED");
                        if !canceled
                            && !error_text.contains("ERR_ABORTED")
                            && let Some((tracked_id, failed_url)) = &main_doc_request
                            && req_id == Some(tracked_id.as_str())
                        {
                            let mut state = snapshot.write().await;
                            state.url = failed_url.clone();
                            state.loading = false;
                            state.load_error = Some(PageLoadError {
                                url: failed_url.clone(),
                                error_code: error_text.to_owned(),
                                is_offline: is_offline_error_code(error_text),
                            });
                        }
                    }
                } else if method == Some("Page.frameNavigated") {
                    if let Some(frame) = value.pointer("/params/frame") {
                        if frame.get("parentId").is_none() {
                            if let Some(fid) = frame.get("id").and_then(Value::as_str) {
                                main_frame_id = Some(fid.to_owned());
                            }
                            let url = frame.get("url").and_then(Value::as_str).unwrap_or_default();
                            let mut state = snapshot.write().await;
                            if url.starts_with("chrome-error://") {
                                state.loading = false;
                                if state.load_error.is_none() {
                                    let fallback_url = last_requested_url
                                        .clone()
                                        .filter(|u| !u.is_empty())
                                        .unwrap_or_else(|| state.url.clone());
                                    state.load_error = Some(PageLoadError {
                                        url: fallback_url,
                                        error_code: "net::ERR_FAILED".into(),
                                        is_offline: false,
                                    });
                                }
                            } else {
                                state.url = url.to_owned();
                                state.title.clear();
                                state.loading = true;
                                state.load_error = None;
                            }
                        }
                    }
                } else if method == Some("Page.loadEventFired") {
                    snapshot.write().await.loading = false;
                    let id = next_id; next_id += 1;
                    title_request_id = Some(id);
                    let request = json!({
                        "id":id,
                        "method":"Runtime.evaluate",
                        "params":{"expression":"({title:document.title,url:location.href})","returnByValue":true}
                    });
                    if writer.send(Message::Text(request.to_string().into())).await.is_err() { break; }
                } else if method == Some("Page.navigatedWithinDocument") {
                    if let Some(url) = value.pointer("/params/url").and_then(Value::as_str) {
                        let mut state = snapshot.write().await;
                        state.url = url.to_owned();
                        state.loading = false;
                    }
                } else if method == Some("Page.documentTitleChanged") {
                    if let Some(title) = value.pointer("/params/title").and_then(Value::as_str) {
                        snapshot.write().await.title = title.to_owned();
                    }
                } else if method == Some("Browser.downloadWillBegin") {
                    if let Some(params) = value.get("params") {
                        if let (Some(guid), Some(url), Some(filename)) = (
                            params.get("guid").and_then(Value::as_str),
                            params.get("url").and_then(Value::as_str),
                            params.get("suggestedFilename").and_then(Value::as_str),
                        ) {
                            let _ = downloads.send(DownloadEvent::WillBegin {
                                guid: guid.to_owned(),
                                url: url.to_owned(),
                                suggested_filename: filename.to_owned(),
                            });
                        }
                    }
                } else if method == Some("Browser.downloadProgress") {
                    if let Some(params) = value.get("params") {
                        if let Some(guid) = params.get("guid").and_then(Value::as_str) {
                            let state = match params.get("state").and_then(Value::as_str) {
                                Some("completed") => DownloadState::Done,
                                Some("canceled") => DownloadState::Failed,
                                _ => DownloadState::InProgress,
                            };
                            let received_bytes = params
                                .get("receivedBytes")
                                .and_then(Value::as_f64)
                                .unwrap_or(0.0)
                                .max(0.0) as u64;
                            let total_bytes = params
                                .get("totalBytes")
                                .and_then(Value::as_f64)
                                .unwrap_or(0.0)
                                .max(0.0) as u64;
                            let _ = downloads.send(DownloadEvent::Progress {
                                guid: guid.to_owned(),
                                state,
                                received_bytes,
                                total_bytes,
                            });
                        }
                    }
                }
            }
            command = commands.recv() => {
                let Some(command) = command else { break; };
                if command.method == "Crow.setMuted" {
                    let muted = command
                        .params
                        .get("muted")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    tab_muted = Some(muted);
                    snapshot.write().await.muted = muted;
                    let expression = format!(
                        "window.__crowAudioBridge && window.__crowAudioBridge.setMuted({muted})"
                    );
                    let mut context_ids: Vec<Option<i64>> = vec![None];
                    context_ids.extend(audio_contexts.iter().map(|id| Some(*id)));
                    for context_id in context_ids {
                        let id = next_id;
                        next_id += 1;
                        let mut params = json!({
                            "expression": expression,
                            "returnByValue": true
                        });
                        if let Some(context_id) = context_id {
                            params["contextId"] = json!(context_id);
                        }
                        let request = json!({
                            "id": id,
                            "method": "Runtime.evaluate",
                            "params": params
                        });
                        let _ = writer.send(Message::Text(request.to_string().into())).await;
                    }
                    if let Some(reply) = command.reply {
                        let _ = reply.send(Ok(json!({ "muted": muted })));
                    }
                    continue;
                }
                let id = next_id; next_id += 1;
                if command.method == "Page.navigate"
                    && let Some(url) = command.params.get("url").and_then(Value::as_str)
                {
                    last_requested_url = Some(url.to_owned());
                    pending_nav_urls.insert(id, url.to_owned());
                    snapshot.write().await.load_error = None;
                }
                if let Some(reply) = command.reply { pending.insert(id, reply); }
                let request = json!({"id":id,"method":command.method,"params":command.params});
                if writer.send(Message::Text(request.to_string().into())).await.is_err() { break; }
            }
        }
    }
    for (_, reply) in pending {
        let _ = reply.send(Err("Chromium connection closed".into()));
    }
}

fn detect_display_geometry() -> (f64, Option<(u32, u32)>) {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
        && let Ok(output) = Command::new("hyprctl").args(["-j", "monitors"]).output()
        && output.status.success()
        && let Ok(monitors) = serde_json::from_slice::<Vec<Value>>(&output.stdout)
    {
        let focused = monitors
            .iter()
            .find(|m| m.get("focused").and_then(Value::as_bool) == Some(true))
            .or_else(|| monitors.first());
        let scale = focused
            .and_then(|m| m.get("scale"))
            .and_then(Value::as_f64)
            .filter(|s| s.is_finite() && *s >= 1.0 && *s <= 4.0)
            .unwrap_or(1.0);
        let size = focused.and_then(|m| {
            let w = m.get("width").and_then(Value::as_u64)? as u32;
            let h = m.get("height").and_then(Value::as_u64)? as u32;
            ((800..=7680).contains(&w) && (600..=4320).contains(&h)).then_some((w, h))
        });
        return (scale, size);
    }
    for key in ["CROW_SCALE_FACTOR", "QT_SCALE_FACTOR", "GDK_SCALE"] {
        if let Ok(raw) = std::env::var(key)
            && let Ok(val) = raw.trim().parse::<f64>()
            && val.is_finite()
            && (1.0..=4.0).contains(&val)
        {
            return (val, None);
        }
    }
    (1.0, None)
}

fn chromium_executable() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("CROW_CHROMIUM") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    [
        "chromium",
        "chromium-browser",
        "google-chrome",
        "google-chrome-stable",
    ]
    .into_iter()
    .find_map(|name| find_in_path(name))
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

fn profile_path() -> Result<PathBuf> {
    Ok(data_root()?.join("Chromium"))
}

fn private_profiles_root() -> Result<PathBuf> {
    Ok(data_root()?.join("Private"))
}

fn create_private_profile_dir(root: &std::path::Path, pid: u32) -> Result<PathBuf> {
    std::fs::create_dir_all(root)?;
    harden_profile_dir(root)?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = root.join(format!("session-{pid}-{nanos}"));
    std::fs::create_dir_all(&dir)?;
    harden_profile_dir(&dir)?;
    Ok(dir)
}

fn parse_private_profile_pid(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("session-")?;
    let pid_str = rest.split('-').next()?;
    pid_str.parse::<u32>().ok()
}

/// Removes leftover ephemeral private-window profiles from crashed processes.
pub fn sweep_stale_private_profiles() {
    let Ok(root) = private_profiles_root() else {
        return;
    };
    sweep_stale_private_profiles_in(&root, crate::multiwindow::process_alive);
}

fn sweep_stale_private_profiles_in(root: &std::path::Path, is_alive: impl Fn(u32) -> bool) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if let Some(pid) = parse_private_profile_pid(name)
            && !is_alive(pid)
        {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

fn harden_profile_dir(profile: &std::path::Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(profile, std::fs::Permissions::from_mode(0o700))
            .with_context(|| {
                format!(
                    "Could not restrict Chromium profile permissions at {}",
                    profile.display()
                )
            })?;
    }
    #[cfg(not(unix))]
    {
        let _ = profile;
    }
    Ok(())
}

/// Returns the serialized HTTP(S) origin for a visited URL, or `None` for
/// non-web URLs and opaque origins.
pub fn origin_from_url(input: &str) -> Option<String> {
    let parsed = Url::parse(input).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let origin = parsed.origin().ascii_serialization();
    (origin != "null").then_some(origin)
}

fn append_cookie_domain_origins(origins: &mut HashSet<String>, domain: &str) {
    let host = domain.trim_start_matches('.');
    if host.is_empty() {
        return;
    }
    for scheme in ["http", "https"] {
        if let Some(origin) = origin_from_url(&format!("{scheme}://{host}")) {
            origins.insert(origin);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_bridge_script_exposes_the_binding_and_mute_control() {
        assert!(AUDIO_BRIDGE_SCRIPT.contains("__crowAudioReport"));
        assert!(AUDIO_BRIDGE_SCRIPT.contains("__crowAudioBridge"));
        assert!(AUDIO_BRIDGE_SCRIPT.contains("setMuted"));
    }

    #[test]
    fn find_bridge_script_exposes_search_step_and_clear() {
        assert!(FIND_BRIDGE_SCRIPT.contains("__crowFind"));
        assert!(FIND_BRIDGE_SCRIPT.contains("crow-find-all"));
        assert!(FIND_BRIDGE_SCRIPT.contains("crow-find-active"));
        assert!(FIND_BRIDGE_SCRIPT.contains("function search("));
        assert!(FIND_BRIDGE_SCRIPT.contains("function step("));
        assert!(FIND_BRIDGE_SCRIPT.contains("function clear("));
    }

    #[test]
    fn permission_bridge_script_guards_sensitive_web_apis() {
        assert!(PERMISSION_BRIDGE_SCRIPT.contains("__crowPermissionRequest"));
        assert!(PERMISSION_BRIDGE_SCRIPT.contains("__crowPermissionBridge"));
        assert!(PERMISSION_BRIDGE_SCRIPT.contains("getUserMedia"));
        assert!(PERMISSION_BRIDGE_SCRIPT.contains("geolocation"));
        assert!(PERMISSION_BRIDGE_SCRIPT.contains("Notification"));
        assert!(PERMISSION_BRIDGE_SCRIPT.contains("clipboard"));
    }

    #[test]
    fn web_origins_include_non_default_ports_and_skip_non_web_urls() {
        assert_eq!(
            origin_from_url("https://example.com:8443/path?q=1").as_deref(),
            Some("https://example.com:8443")
        );
        assert_eq!(
            origin_from_url("http://example.com/").as_deref(),
            Some("http://example.com")
        );
        assert!(origin_from_url("about:blank").is_none());
        assert!(origin_from_url("file:///tmp/page.html").is_none());
    }

    #[test]
    fn cookie_domains_expand_to_http_and_https_origins() {
        let mut origins = HashSet::new();
        append_cookie_domain_origins(&mut origins, ".example.com");
        assert!(origins.contains("https://example.com"));
        assert!(origins.contains("http://example.com"));
    }

    #[test]
    fn profile_directory_is_private() {
        let dir = std::env::temp_dir().join(format!(
            "crow-profile-permissions-test-{}-{}",
            std::process::id(),
            crate::store::now_unix()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        harden_profile_dir(&dir).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn private_profile_sweep_removes_dead_pids_and_keeps_live_ones() {
        let root = std::env::temp_dir().join(format!(
            "crow-private-sweep-test-{}-{}",
            std::process::id(),
            crate::store::now_unix()
        ));
        let dead = create_private_profile_dir(&root, 999_999).unwrap();
        let live = create_private_profile_dir(&root, 42).unwrap();
        assert_eq!(parse_private_profile_pid("session-42-12345"), Some(42));
        assert_eq!(parse_private_profile_pid("other-dir"), None);

        sweep_stale_private_profiles_in(&root, |pid| pid == 42);
        assert!(!dead.exists());
        assert!(live.exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
