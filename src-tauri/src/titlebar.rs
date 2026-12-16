//! A double-click on the parts of the window you drag it by.
//!
//! macOS lets people choose what a double-click on a title bar does (System
//! Settings › Desktop & Dock: Zoom, Fill, Minimize or Do Nothing). Ruddy has no
//! title bar of its own: the projects' top row and the card's head stand in for
//! it (`data-tauri-drag-region`), and Tauri's script for those always zooms. The
//! window sends the double-click here instead (`src/lib/chrome.ts`).

use tauri::{Runtime, Window};

/// What a double-click on the title bar does.
#[derive(Debug, PartialEq, Eq)]
enum Action {
    /// Zoom. For Ruddy's window Fill does the same: the window fills the screen,
    /// and a second double-click puts it back.
    Zoom,
    Minimize,
    Nothing,
}

/// The setting as System Settings writes it to the global `AppleActionOnDoubleClick`:
/// Maximize (shown as Zoom), Fill, Minimize or None. AppKit registers Maximize for it,
/// so an unset setting zooms.
fn action(setting: Option<&str>) -> Action {
    match setting {
        Some("Minimize") => Action::Minimize,
        Some("None") => Action::Nothing,
        _ => Action::Zoom,
    }
}

/// A key of the global domain as `defaults` prints it, or None when it is not set.
fn global_default(key: &str) -> Option<String> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let out = crate::sys::command("/usr/bin/defaults").args(["read", "-g", key]).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Does what the system setting says. It is read each time, so a change in
/// System Settings counts at once.
#[tauri::command]
pub async fn title_bar_double_click<R: Runtime>(window: Window<R>) -> Result<(), String> {
    let done = match action(global_default("AppleActionOnDoubleClick").as_deref()) {
        Action::Minimize => window.minimize(),
        Action::Nothing => Ok(()),
        Action::Zoom if window.is_maximized().unwrap_or(false) => window.unmaximize(),
        Action::Zoom => window.maximize(),
    };
    done.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_bar_does_what_the_setting_says() {
        assert_eq!(action(Some("Maximize")), Action::Zoom);
        assert_eq!(action(Some("Fill")), Action::Zoom);
        assert_eq!(action(Some("Minimize")), Action::Minimize);
        assert_eq!(action(Some("None")), Action::Nothing);
    }

    #[test]
    fn an_unset_or_unknown_setting_zooms_as_appkit_does() {
        assert_eq!(action(None), Action::Zoom);
        assert_eq!(action(Some("Tile")), Action::Zoom);
    }

    #[test]
    fn the_setting_is_read_from_the_global_domain() {
        // Whatever this Mac says, reading it must not fail in a way that panics,
        // and a key that cannot exist reads as unset.
        let _ = global_default("AppleActionOnDoubleClick");
        assert_eq!(global_default("RuddyNoSuchKeyForATest"), None);
    }

    /// Windows has Ruddy's own title strip (TitleBar.tsx): tauri.windows.conf.json turns the
    /// system's off, and its window replaces tauri.conf.json's whole. So the two must agree on
    /// all but the title bar.
    #[test]
    fn the_windows_window_is_the_same_window_without_its_title_bar() {
        let main: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let windows: serde_json::Value = serde_json::from_str(include_str!("../tauri.windows.conf.json")).unwrap();
        let mut expected = main["app"]["windows"][0].as_object().unwrap().clone();
        for mac_only in ["titleBarStyle", "hiddenTitle", "trafficLightPosition"] {
            expected.remove(mac_only);
        }
        expected.insert("decorations".into(), false.into());
        assert_eq!(windows["app"]["windows"], serde_json::json!([expected]));
    }
}
