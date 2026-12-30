# Crow

Crow is a browser monorepo containing a Rust desktop browser and an experimental Android browser.

Created by [justfoura](https://justfoura.dev).

## Status

- **Desktop (`desktop/`):** In active development. Native Rust and egui UI backed by headless Chromium over the Chrome DevTools Protocol, with a local loopback API for AI agents.
- **Android (`android/`):** Experimental. Mobile and tablet adaptation of the Crow shell backed by GeckoView 160.

## Repository layout

| Path | Status | Description |
| --- | --- | --- |
| `desktop/` | Active development | Rust and egui desktop browser (`Cargo.toml`, `src/`, `assets/`) |
| `android/` | Experimental | Android app for Android 8.0+ using GeckoView 160 |
| `docs/` | Active | Architecture and protocol plans, including [docs/AGENT-MCP.md](docs/AGENT-MCP.md) |
| `scripts/` | Active | Local development launch script (`scripts/crow-dev-launch.sh`) |

## Desktop app

The desktop app is in active development.

### Requirements

- Rust toolchain
- Chromium installed on `PATH`, or set `CROW_CHROMIUM=/path/to/chromium`
- On Linux, the system libraries required by `eframe` and `winit` for X11 or Wayland

### Run

```sh
cd desktop
cargo run --release
```

Run tests with:

```sh
cd desktop
cargo test
```

### Design and behavior

Crow runs one headless Chromium process and streams the active page into a native Rust UI drawn with `egui`. Each tab is a separate Chromium page with its own history and rendered state, sharing the same browser profile and cookies.

The desktop window is borderless and transparent so the right sidebar uses real compositor blur where supported. When the sidebar is closed, a single chevron sits at the top-right window edge and reveals the sidebar toggle and close button on hover. Floating controls switch between dark and light ink based on the page pixels behind them.

The sidebar holds the Crow logo, Back, Forward, and Reload buttons, a New tab button, tab search, pinned tabs, collapsible tab folders, the vertical tab list, and a Settings button. The main panel holds the address bar and page area. When unfocused, the address bar shows the current host; focusing it reveals the full URL.

The new-tab page has a search field with a search engine picker for Google, DuckDuckGo, or Bing, plus an image-search button that opens Google Lens in the current tab. Google is the default search engine. Inputs with `http://`, `https://`, or `about:` schemes navigate directly. Dotted hostnames, IP addresses, and `localhost` with an optional port open as HTTPS. Other text searches with the selected provider.

Chrome colors are defined in `desktop/src/theme.rs`.

### Storage and clearing

- Crow encrypts its settings, saved tabs, history, and download records with AES-256-GCM using a key stored in the OS keyring. If an encrypted file cannot be read or validated, Crow leaves it untouched and pauses storage writes instead of overwriting it with defaults.
- Chromium's profile lives under the OS user data directory in `Chromium` with `0700` permissions on Unix. On Linux, Crow requests Chromium's `gnome-libsecret` password store integration.
- Opening Settings, Privacy, and choosing Clear site data clears cookies, cache, and site storage for origins Crow knows about from open tabs, visited tabs, Crow history, and current cookie domains. It does not remove saved passwords or Chromium's internal profile history. Clear history removes Crow's saved history list, and holding a tab's close control clears cookies and site data for that tab's visited origins.

### Keyboard shortcuts

All shortcuts can be changed in Settings under Keybinds. Click a shortcut, press the new keys, or press `Esc` to cancel.

- `Ctrl`/`Cmd` + `L`: focus and select the address field
- `Ctrl`/`Cmd` + `T`: open a new tab
- `Ctrl`/`Cmd` + `W`: close the active tab
- `Ctrl`/`Cmd` + `Shift` + `T`: reopen the last closed tab
- `Ctrl`/`Cmd` + `Tab`: switch to the next tab
- `Ctrl`/`Cmd` + `Shift` + `Tab`: switch to the previous tab
- `Ctrl`/`Cmd` + `Shift` + `N`: open a new private window
- `Ctrl`/`Cmd` + `,`: open Settings

### Agent API

On startup, the desktop app binds a random port on `127.0.0.1`, prints its address and a per-launch bearer token to stderr, and requires that token on every request.

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/status` | Browser engine and current URL and loading state |
| `POST` | `/api/navigate` | Navigate to a URL, or search a query with the selected provider (`google`, `duckduckgo`, `bing`, or `brave`) |
| `POST` | `/api/navigation/back` | Go back |
| `POST` | `/api/navigation/forward` | Go forward |
| `POST` | `/api/navigation/reload` | Reload the current page |
| `GET` | `/api/page` | Read the current URL, title, and up to 20,000 characters of visible page text |
| `GET` | `/api/tools` | JSON tool catalog and link to the MCP plan |

Example request:

```sh
curl -X POST http://127.0.0.1:PORT/api/navigate \
  -H "Authorization: Bearer $CROW_AGENT_TOKEN" \
  -H 'content-type: application/json' \
  -d '{"url":"https://example.com"}'
```

Set `CROW_AGENT_TOKEN` before launching Crow to use a fixed token, or set `CROW_AGENT_API=0` to disable the API for that launch. Without `CROW_AGENT_TOKEN`, Crow generates a fresh token on each launch.

The planned MCP transport and tool design are documented in [docs/AGENT-MCP.md](docs/AGENT-MCP.md). The current loopback API is an initial bridge that operates on the active tab; Crow does not implement the MCP protocol yet.

## Android app

The Android app in `android/` is **experimental**. Expect rough edges, missing features compared to desktop, and breaking changes.

### Overview

Crow for Android targets Android 8.0, API 26, and newer using GeckoView 160 as its page engine. It adapts the desktop Crow interface to phones and tablets:

- Phones and portrait tablets use a single main window with a slide-in sidebar drawer.
- Landscape tablets with at least 720 dp of window width automatically dock the sidebar beside the page. The docked sidebar stays visible across tab switches and settings and hides in full screen.
- Includes regular and private tabs with isolated GeckoView contexts, pinned tabs, collapsible tab folders, bookmarks, history, downloads with live progress and cancellation, find in page, save as PDF, desktop site toggle, page prompts, and per-site permission controls.

### Built-in protection and storage

Fresh installs turn on built-in protections without an account or external setup: tracker blocking, third-party cookie blocking, fingerprinting protection, HTTPS-only mode, Safe Browsing alerts, HTTPS-only downloads, and encrypted DNS via Cloudflare's Firefox resolver (`https://mozilla.cloudflare-dns.com/dns-query`) in encrypted-only mode with no plaintext fallback. Encrypted DNS does not hide destination IP addresses and does not guarantee ECH on every site.

Favicons load only from the page's own origin over HTTPS. Remote search suggestions are skipped for URLs and local hosts.

Settings and browsing records are stored as SharedPreferences and JSON files in app-private storage. Encryption at rest is not enabled on Android yet.

### Deferred desktop features

The following desktop features are not implemented on Android yet: keybinds, the agent loopback API, release update checks, the encrypted vault, per-site page zoom, image search, and tab mute.

### Build

Configure Java and the Android SDK, then run:

```sh
cd android
./gradlew :app:assembleDebug
```

Run unit tests with:

```sh
cd android
./gradlew :app:testDebugUnitTest
```

The debug APK is written to `android/app/build/outputs/apk/debug/app-arm64-v8a-debug.apk` with debug package `dev.crow.browser.dev`. Install it on a connected device with:

```sh
adb install -r android/app/build/outputs/apk/debug/app-arm64-v8a-debug.apk
```

## Contact

For questions and inquiries, email [justfoura.dev@proton.me](mailto:justfoura.dev@proton.me).

For chatting, join the [Discord server](https://discord.com/invite/eZDUF5xgYM).

## Contributing

You can open issues, pull requests, and discussions on GitHub at https://github.com/JustFoura/Crow. Because Crow is a small personal open source project, issues, pull requests, and discussions may not always receive a quick response.

## License

Crow is licensed under the [MIT License](LICENSE). See [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md) for bundled and linked third-party notices.
