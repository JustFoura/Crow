use std::collections::HashMap;

use eframe::egui;
use serde::{Deserialize, Serialize};

/// Every browser action that can have its own keyboard shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeybindAction {
    CloseTab,
    NewTab,
    ReopenClosedTab,
    NewPrivateWindow,
    NextTab,
    PreviousTab,
    FocusAddress,
    Reload,
    FindInPage,
    FindNext,
    FindPrevious,
    Print,
    BookmarkPage,
    ToggleBookmarksBar,
    OpenBookmarks,
    SearchTabs,
    OpenHistory,
    OpenDownloads,
    OpenSettings,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    ToggleFullscreen,
}

impl KeybindAction {
    pub const ALL: [Self; 23] = [
        Self::CloseTab,
        Self::NewTab,
        Self::ReopenClosedTab,
        Self::NewPrivateWindow,
        Self::NextTab,
        Self::PreviousTab,
        Self::FocusAddress,
        Self::Reload,
        Self::FindInPage,
        Self::FindNext,
        Self::FindPrevious,
        Self::Print,
        Self::BookmarkPage,
        Self::ToggleBookmarksBar,
        Self::OpenBookmarks,
        Self::SearchTabs,
        Self::OpenHistory,
        Self::OpenDownloads,
        Self::OpenSettings,
        Self::ZoomIn,
        Self::ZoomOut,
        Self::ResetZoom,
        Self::ToggleFullscreen,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CloseTab => "Close tab",
            Self::NewTab => "New tab",
            Self::ReopenClosedTab => "Reopen closed tab",
            Self::NewPrivateWindow => "New private window",
            Self::NextTab => "Next tab",
            Self::PreviousTab => "Previous tab",
            Self::FocusAddress => "Focus address bar",
            Self::Reload => "Reload page",
            Self::FindInPage => "Find in page",
            Self::FindNext => "Find next match",
            Self::FindPrevious => "Find previous match",
            Self::Print => "Print to PDF",
            Self::BookmarkPage => "Bookmark this page",
            Self::ToggleBookmarksBar => "Toggle bookmarks bar",
            Self::OpenBookmarks => "Open bookmarks",
            Self::SearchTabs => "Search tabs",
            Self::OpenHistory => "Open history",
            Self::OpenDownloads => "Open downloads",
            Self::OpenSettings => "Open settings",
            Self::ZoomIn => "Zoom in",
            Self::ZoomOut => "Zoom out",
            Self::ResetZoom => "Reset zoom",
            Self::ToggleFullscreen => "Toggle full screen",
        }
    }

    pub fn default_chord(self) -> KeyChord {
        let chord = |key: &str, command: bool, shift: bool| KeyChord {
            key: key.to_owned(),
            command,
            shift,
            alt: false,
        };
        match self {
            Self::CloseTab => chord("W", true, false),
            Self::NewTab => chord("T", true, false),
            Self::ReopenClosedTab => chord("T", true, true),
            Self::NewPrivateWindow => chord("N", true, true),
            Self::NextTab => chord("Tab", true, false),
            Self::PreviousTab => chord("Tab", true, true),
            Self::FocusAddress => chord("L", true, false),
            Self::Reload => chord("R", true, false),
            Self::FindInPage => chord("F", true, false),
            Self::FindNext => chord("F3", false, false),
            Self::FindPrevious => chord("F3", false, true),
            Self::Print => chord("P", true, false),
            Self::BookmarkPage => chord("D", true, false),
            Self::ToggleBookmarksBar => chord("B", true, true),
            Self::OpenBookmarks => chord("O", true, true),
            Self::SearchTabs => chord("A", true, true),
            Self::OpenHistory => chord("H", true, false),
            Self::OpenDownloads => chord("J", true, false),
            Self::OpenSettings => chord("Comma", true, false),
            Self::ZoomIn => chord("Equals", true, false),
            Self::ZoomOut => chord("Minus", true, false),
            Self::ResetZoom => chord("0", true, false),
            Self::ToggleFullscreen => chord("F11", false, false),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyChord {
    /// Canonical `egui::Key::name()` value.
    pub key: String,
    #[serde(default)]
    pub command: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub alt: bool,
}

impl KeyChord {
    pub fn from_egui(key: egui::Key, modifiers: egui::Modifiers) -> Option<Self> {
        let mut key = key;
        let mut shift = modifiers.shift;
        // Ctrl+= and Ctrl++ are the same zoom shortcut on most layouts.
        if matches!(key, egui::Key::Plus | egui::Key::Equals) {
            key = egui::Key::Equals;
            shift = false;
        }
        Some(Self {
            key: key.name().to_owned(),
            command: modifiers.command || modifiers.ctrl || modifiers.mac_cmd,
            shift,
            alt: modifiers.alt,
        })
    }

    pub fn parsed_key(&self) -> Option<egui::Key> {
        egui::Key::from_name(&self.key)
    }

    /// Shortcuts need Ctrl/Cmd or Alt, or must be a function key, so plain
    /// typing never gets hijacked by the browser chrome.
    pub fn allows_binding(&self) -> bool {
        let Some(key) = self.parsed_key() else {
            return false;
        };
        if key == egui::Key::Escape {
            return false;
        }
        if self.command || self.alt {
            return true;
        }
        is_function_key(key)
    }

    /// True when both chords describe the same key combination.
    pub fn is_same_binding(&self, other: &Self) -> bool {
        self.command == other.command
            && self.alt == other.alt
            && self.is_same_key_and_shift(other)
    }

    fn is_same_key_and_shift(&self, other: &Self) -> bool {
        let (Some(a), Some(b)) = (self.parsed_key(), other.parsed_key()) else {
            return self.key == other.key && self.shift == other.shift;
        };
        let plus_like = |key: egui::Key| matches!(key, egui::Key::Plus | egui::Key::Equals);
        if plus_like(a) || plus_like(b) {
            return plus_like(a) && plus_like(b);
        }
        a == b && self.shift == other.shift
    }

    pub fn matches(&self, key: egui::Key, modifiers: egui::Modifiers) -> bool {
        let Some(bound) = self.parsed_key() else {
            return false;
        };
        let plus_like = |key: egui::Key| matches!(key, egui::Key::Plus | egui::Key::Equals);
        let key_matches = bound == key || (plus_like(bound) && plus_like(key));
        if !key_matches {
            return false;
        }
        let shift_matches = if plus_like(bound) {
            true
        } else {
            modifiers.shift == self.shift
        };
        let command = modifiers.command || modifiers.ctrl || modifiers.mac_cmd;
        command == self.command && modifiers.alt == self.alt && shift_matches
    }

    pub fn display(&self) -> String {
        let mut parts = Vec::new();
        if self.command {
            parts.push(if cfg!(target_os = "macos") {
                "Cmd".to_owned()
            } else {
                "Ctrl".to_owned()
            });
        }
        if self.alt {
            parts.push("Alt".to_owned());
        }
        if self.shift {
            parts.push("Shift".to_owned());
        }
        parts.push(key_label(&self.key));
        parts.join("+")
    }
}

fn is_function_key(key: egui::Key) -> bool {
    key.name().starts_with('F') && key.name()[1..].chars().all(|c| c.is_ascii_digit())
}

fn key_label(key: &str) -> String {
    match key {
        "Equals" | "Plus" => "=".to_owned(),
        "Minus" => "-".to_owned(),
        "Comma" => ",".to_owned(),
        "Period" => ".".to_owned(),
        "Slash" => "/".to_owned(),
        "Backtick" => "`".to_owned(),
        "OpenBracket" => "[".to_owned(),
        "CloseBracket" => "]".to_owned(),
        "Semicolon" => ";".to_owned(),
        "Quote" => "'".to_owned(),
        "Backslash" => "\\".to_owned(),
        "ArrowUp" | "Up" => "↑".to_owned(),
        "ArrowDown" | "Down" => "↓".to_owned(),
        "ArrowLeft" | "Left" => "←".to_owned(),
        "ArrowRight" | "Right" => "→".to_owned(),
        other => other.to_owned(),
    }
}

/// Saved overrides on top of the default shortcuts. Missing actions use defaults.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Keybinds(pub HashMap<KeybindAction, KeyChord>);

impl Keybinds {
    pub fn chord(&self, action: KeybindAction) -> KeyChord {
        self.0
            .get(&action)
            .cloned()
            .unwrap_or_else(|| action.default_chord())
    }

    pub fn set(&mut self, action: KeybindAction, chord: KeyChord) {
        if chord.is_same_binding(&action.default_chord()) {
            self.0.remove(&action);
        } else {
            self.0.insert(action, chord);
        }
    }

    pub fn reset(&mut self, action: KeybindAction) {
        self.0.remove(&action);
    }

    pub fn reset_all(&mut self) {
        self.0.clear();
    }

    pub fn is_customized(&self, action: KeybindAction) -> bool {
        self.0
            .get(&action)
            .is_some_and(|chord| !chord.is_same_binding(&action.default_chord()))
    }

    pub fn any_customized(&self) -> bool {
        KeybindAction::ALL
            .iter()
            .any(|action| self.is_customized(*action))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods(command: bool, shift: bool) -> egui::Modifiers {
        egui::Modifiers {
            command,
            ctrl: command,
            shift,
            ..Default::default()
        }
    }

    #[test]
    fn default_chords_are_valid_and_unique() {
        for action in KeybindAction::ALL {
            let chord = action.default_chord();
            assert!(chord.allows_binding(), "{} is not bindable", action.label());
        }
        for (i, a) in KeybindAction::ALL.iter().enumerate() {
            for b in KeybindAction::ALL.iter().skip(i + 1) {
                assert!(
                    !a.default_chord().is_same_binding(&b.default_chord()),
                    "{} and {} share a default shortcut",
                    a.label(),
                    b.label()
                );
            }
        }
    }

    #[test]
    fn chord_matching_handles_modifiers_and_zoom_keys() {
        assert!(KeybindAction::CloseTab
            .default_chord()
            .matches(egui::Key::W, mods(true, false)));
        assert!(!KeybindAction::CloseTab
            .default_chord()
            .matches(egui::Key::W, mods(true, true)));
        assert!(KeybindAction::PreviousTab
            .default_chord()
            .matches(egui::Key::Tab, mods(true, true)));
        assert!(KeybindAction::FindPrevious
            .default_chord()
            .matches(egui::Key::F3, mods(false, true)));
        let zoom = KeybindAction::ZoomIn.default_chord();
        assert!(zoom.matches(egui::Key::Equals, mods(true, false)));
        assert!(zoom.matches(egui::Key::Plus, mods(true, true)));
        assert!(!zoom.allows_binding() == false);
    }

    #[test]
    fn capture_normalizes_plus_and_rejects_plain_typing() {
        let captured = KeyChord::from_egui(egui::Key::Plus, mods(true, true)).unwrap();
        assert_eq!(captured.key, "Equals");
        assert!(captured.matches(egui::Key::Plus, mods(true, true)));
        let plain = KeyChord::from_egui(egui::Key::K, egui::Modifiers::NONE).unwrap();
        assert!(!plain.allows_binding());
        let function = KeyChord::from_egui(egui::Key::F5, egui::Modifiers::NONE).unwrap();
        assert!(function.allows_binding());
        let escape = KeyChord::from_egui(egui::Key::Escape, mods(true, false)).unwrap();
        assert!(!escape.allows_binding());
    }

    #[test]
    fn keybind_overrides_apply_reset_and_serialize() {
        let mut binds = Keybinds::default();
        assert!(!binds.is_customized(KeybindAction::CloseTab));
        let custom = KeyChord {
            key: "Q".to_owned(),
            command: true,
            shift: false,
            alt: false,
        };
        binds.set(KeybindAction::CloseTab, custom.clone());
        assert!(binds.is_customized(KeybindAction::CloseTab));
        assert_eq!(binds.chord(KeybindAction::CloseTab), custom);
        let encoded = serde_json::to_string(&binds).unwrap();
        let decoded: Keybinds = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.chord(KeybindAction::CloseTab), custom);
        binds.set(KeybindAction::CloseTab, custom);
        binds.set(KeybindAction::CloseTab, KeybindAction::CloseTab.default_chord());
        assert!(!binds.is_customized(KeybindAction::CloseTab));
        binds.reset_all();
        assert!(!binds.any_customized());
    }

    #[test]
    fn display_formats_readable_shortcuts() {
        assert_eq!(KeybindAction::CloseTab.default_chord().display(), "Ctrl+W");
        assert_eq!(
            KeybindAction::ReopenClosedTab.default_chord().display(),
            "Ctrl+Shift+T"
        );
        assert_eq!(KeybindAction::FindPrevious.default_chord().display(), "Shift+F3");
        assert_eq!(KeybindAction::ZoomIn.default_chord().display(), "Ctrl+=");
    }
}
