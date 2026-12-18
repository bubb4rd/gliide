//! The main window: built from `tauri.conf.json` (where `create` is false). On macOS it uses a transparent overlay
//! titlebar with the native sidebar material behind the webview (DESIGN.md Layout); on Windows it removes the native
//! titlebar (`decorations: false`, keeping the DWM shadow, rounded corners, resize borders and Aero Snap) so the app's
//! own 52px toolbar carries the drag region and caption buttons; on other OSes it keeps a clean native titlebar.

use tauri::{App, TitleBarStyle, WebviewWindowBuilder, utils::config::WindowConfig};

/// Set before any page script runs so `app.html` and `platform.ts` know the host OS before first paint.
const PLATFORM_SCRIPT: &str = if cfg!(target_os = "macos") {
    "window.__EZ_PLATFORM__ = \"macos\";"
} else if cfg!(target_os = "windows") {
    "window.__EZ_PLATFORM__ = \"windows\";"
} else {
    "window.__EZ_PLATFORM__ = \"other\";"
};

/// Set before any page script runs when the native material sits behind the webview; `app.html` turns it into
/// `data-vibrancy` on the root so CSS lets the sidebar go translucent. Without it the sidebar stays opaque.
#[cfg(target_os = "macos")]
const VIBRANCY_FLAG: &str = "window.__EZ_VIBRANCY__ = true;";

/// Strips macOS-only overlay/transparency flags and drops the native Windows titlebar while keeping DWM shadow,
/// rounded corners, resize borders and taskbar-aware maximization so `Toolbar` carries the window chrome.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_window_config(mut config: WindowConfig) -> WindowConfig {
    config.transparent = false;
    config.decorations = false;
    config.shadow = true;
    config.hidden_title = false;
    config.title_bar_style = TitleBarStyle::Visible;
    config.traffic_light_position = None;
    config
}

/// Strips macOS-only overlay/transparency flags so Linux and other OSes get a clean native titlebar and opaque surface.
#[cfg_attr(any(target_os = "macos", target_os = "windows"), allow(dead_code))]
fn native_window_config(mut config: WindowConfig) -> WindowConfig {
    config.transparent = false;
    config.decorations = true;
    config.hidden_title = false;
    config.title_bar_style = TitleBarStyle::Visible;
    config.traffic_light_position = None;
    config
}

/// Creates the main window and puts the sidebar material behind it on macOS.
pub fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == "main")
        .ok_or("tauri.conf.json has no window labelled \"main\"")?
        .clone();

    #[cfg(target_os = "windows")]
    let config = windows_window_config(config);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let config = native_window_config(config);

    let builder = WebviewWindowBuilder::from_config(app.handle(), &config)?
        .initialization_script(PLATFORM_SCRIPT);

    #[cfg(target_os = "macos")]
    {
        use window_vibrancy::{NSVisualEffectMaterial, NSVisualEffectState, apply_vibrancy};

        let window = builder.initialization_script(VIBRANCY_FLAG).build()?;
        // Like Finder's sidebar: the material dims when the window is inactive.
        let applied = apply_vibrancy(
            &window,
            NSVisualEffectMaterial::Sidebar,
            Some(NSVisualEffectState::FollowsWindowActiveState),
            None,
        );
        if let Err(e) = applied {
            // Keep the opaque `--sidebar` fallback rather than showing the desktop through the window.
            eprintln!("gliide: sidebar vibrancy unavailable ({e}); using the opaque sidebar");
            window.eval("delete window.__EZ_VIBRANCY__; document.documentElement.removeAttribute('data-vibrancy');")?;
        }
    }
    #[cfg(not(target_os = "macos"))]
    builder.build()?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn macos_overlay_config() -> WindowConfig {
        WindowConfig {
            transparent: true,
            decorations: true,
            shadow: false,
            hidden_title: true,
            title_bar_style: TitleBarStyle::Overlay,
            traffic_light_position: Some(tauri::utils::config::LogicalPosition { x: 20.0, y: 28.0 }),
            ..Default::default()
        }
    }

    #[test]
    fn windows_window_config_uses_borderless_shadowed_chrome() {
        let cfg = windows_window_config(macos_overlay_config());
        assert!(!cfg.transparent);
        assert!(!cfg.decorations);
        assert!(cfg.shadow);
        assert!(!cfg.hidden_title);
        assert!(matches!(cfg.title_bar_style, TitleBarStyle::Visible));
        assert!(cfg.traffic_light_position.is_none());
    }

    #[test]
    fn native_window_config_clears_macos_overlay_and_transparency() {
        let cfg = native_window_config(macos_overlay_config());
        assert!(!cfg.transparent);
        assert!(cfg.decorations);
        assert!(!cfg.hidden_title);
        assert!(matches!(cfg.title_bar_style, TitleBarStyle::Visible));
        assert!(cfg.traffic_light_position.is_none());
    }
}
