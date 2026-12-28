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
#[cfg(any(target_os = "macos", target_os = "windows"))]
const VIBRANCY_FLAG: &str = "window.__EZ_VIBRANCY__ = true;";

/// Returns true on Windows 11 (build 22000+) when desktop transparency effects are enabled so Mica renders cleanly;
/// returns false on Windows 10 or when transparency is disabled in Windows Personalization settings.
#[cfg(target_os = "windows")]
fn windows_mica_eligible() -> bool {
    let build = windows_registry::LOCAL_MACHINE
        .open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .ok()
        .and_then(|k| k.get_string("CurrentBuildNumber").ok())
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(0);
    if build < 22_000 {
        return false;
    }
    let transparency = windows_registry::CURRENT_USER
        .open(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .ok()
        .and_then(|k| k.get_u32("EnableTransparency").ok())
        .unwrap_or(1);
    transparency != 0
}

/// Strips macOS-only overlay/transparency flags and drops the native Windows titlebar while keeping DWM shadow,
/// rounded corners, resize borders and taskbar-aware maximization so `Toolbar` carries the window chrome.
/// Enables transparent WebView2 backing only when Windows 11 Mica will be applied (`mica == true`).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_window_config(mut config: WindowConfig, mica: bool) -> WindowConfig {
    config.transparent = mica;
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
    let mica = windows_mica_eligible();
    #[cfg(target_os = "windows")]
    let config = windows_window_config(config, mica);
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
    #[cfg(target_os = "windows")]
    {
        if mica {
            let window = builder.initialization_script(VIBRANCY_FLAG).build()?;
            if let Err(e) = window_vibrancy::apply_mica(&window, None) {
                eprintln!("gliide: Windows Mica unavailable ({e}); using the opaque sidebar");
                window.eval(
                    "delete window.__EZ_VIBRANCY__; document.documentElement.removeAttribute('data-vibrancy');",
                )?;
            }
        } else {
            builder.build()?;
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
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
        let opaque = windows_window_config(macos_overlay_config(), false);
        assert!(!opaque.transparent);
        assert!(!opaque.decorations);
        assert!(opaque.shadow);
        assert!(!opaque.hidden_title);
        assert!(matches!(opaque.title_bar_style, TitleBarStyle::Visible));
        assert!(opaque.traffic_light_position.is_none());

        let mica = windows_window_config(macos_overlay_config(), true);
        assert!(mica.transparent);
        assert!(!mica.decorations);
        assert!(mica.shadow);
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
