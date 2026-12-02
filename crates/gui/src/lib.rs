//! The syswatch desktop app.
//!
//! - [`monitor`] owns a machine's sampled data, independent of any window, and
//!   [`hosts`] the other machines,
//! - [`preferences`] is what people set,
//! - [`window`] is the window's view tree over it,
//! - [`components`] are the pieces views are built from: panels, charts, bars
//!   and readings,
//! - [`command`] is everything the app can be asked to do,
//! - [`theme`] resolves tones and chart hues to colours, and [`layout`] holds
//!   the sizes views share.
//!
//! What views show comes from [`syswatch_core::panels`] and
//! [`syswatch_core::procs`]; nothing here computes a statistic.

use std::borrow::Cow;

use anyhow::Context as _;
use ely_core::theme::ActiveTheme as _;
use gpui::{
    point, px, size, App, AppContext as _, Bounds, Pixels, Point, SharedString, Size,
    TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowOptions,
};

pub mod command;
pub mod components;
pub mod elevation;
pub mod hosts;
pub mod layout;
pub mod monitor;
pub mod preferences;
pub mod theme;
pub mod window;

use command::Quit;
use hosts::Hosts;
use monitor::Monitor;
use preferences::Preferences;
use window::MainWindow;

/// The bundled font: Maple Mono, as in t3code-rust, with the Nerd Font icons
/// process rows use, so no font has to be installed.
pub const FONT: &str = "Maple Mono Normal NF";

pub(crate) const TICK_MS: u64 = 1000;
const WINDOW_SIZE: Size<Pixels> = size(px(1400.), px(940.));
const WINDOW_MIN_SIZE: Size<Pixels> = size(px(640.), px(400.));
/// Room for the title bar a Linux window manager may add. On macOS the toolbar is
/// the title bar.
const TITLE_BAR: Pixels = if cfg!(target_os = "macos") {
    px(0.)
} else {
    px(40.)
};

/// Make fonts and the theme available to views.
pub fn init(cx: &mut App) -> anyhow::Result<()> {
    init_with(init_ely, cx)
}

/// The same, with Ely set up by `init_ely`.
pub fn init_with(
    init_ely: impl FnOnce(&mut App) -> anyhow::Result<()>,
    cx: &mut App,
) -> anyhow::Result<()> {
    cx.text_system()
        .add_fonts(vec![
            Cow::Borrowed(include_bytes!(
                "../assets/fonts/MapleMonoNormal-NF-Regular.ttf"
            )),
            Cow::Borrowed(include_bytes!(
                "../assets/fonts/MapleMonoNormal-NF-Bold.ttf"
            )),
        ])
        .context("load the bundled font")?;
    init_ely(cx)?;
    command::bind_finding(cx);
    command::bind_navigation(cx);
    theme::init(cx);
    Ok(())
}

#[cfg(not(test))]
fn init_ely(cx: &mut App) -> anyhow::Result<()> {
    ely_core::init(cx)
}

/// Test platforms have no assets to load Ely's fonts from.
#[cfg(test)]
fn init_ely(cx: &mut App) -> anyhow::Result<()> {
    ely_core::init_for_tests(cx);
    Ok(())
}

/// Where the window opens: centered, at its preferred size where the display has
/// room for it and its title bar. The origin is the title bar's, the size is not.
fn opening_bounds(visible: Bounds<Pixels>) -> Bounds<Pixels> {
    let room = size(visible.size.width, visible.size.height - TITLE_BAR);
    let opened = WINDOW_SIZE.min(&room).max(&WINDOW_MIN_SIZE);
    let mut bounds = Bounds::centered_at(visible.center(), opened);
    bounds.origin.y -= TITLE_BAR / 2.;
    bounds
}

/// Where macOS draws the window's buttons: Ely centers them in its own title bar,
/// which is shorter than the toolbar.
fn traffic_lights(cx: &App) -> Point<Pixels> {
    let theme = cx.theme();
    let taller = layout::TOOLBAR - theme.titlebar_height().to_pixels(theme.base_rem());
    theme.traffic_light_origin() + point(px(0.), taller / 2.)
}

/// Open the app's window over live samples.
pub fn launch(cx: &mut App) -> anyhow::Result<()> {
    init(cx)?;
    cx.on_action(|_: &Quit, cx| cx.quit());
    command::bind(cx);
    cx.set_menus(command::menus());
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
    let monitor = cx.new(|cx| Monitor::live(TICK_MS, cx));
    let hosts = cx.new(|_| Hosts::of_user());
    let preferences = cx.new(|_| Preferences::of_user());
    let bounds = match cx.primary_display() {
        Some(display) => opening_bounds(display.visible_bounds()),
        None => Bounds::centered(None, WINDOW_SIZE, cx),
    };
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(WINDOW_MIN_SIZE),
            titlebar: Some(TitlebarOptions {
                title: Some(SharedString::from("SysWatch")),
                appears_transparent: true,
                // AppKit answers on the main thread; tests run off it.
                traffic_light_position: (!cx.is_test()).then(|| traffic_lights(cx)),
            }),
            app_owns_titlebar_drag: true,
            window_decorations: Some(WindowDecorations::Client),
            // Where the app draws the frame, its corners and shadow show the
            // desktop. Elsewhere the window's own fill covers everything.
            window_background: if cfg!(target_os = "linux") {
                WindowBackgroundAppearance::Transparent
            } else {
                WindowBackgroundAppearance::Opaque
            },
            app_id: Some("syswatch".into()),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| MainWindow::new(monitor, hosts, preferences, window, cx)),
    )
    .context("open the window")?;
    cx.activate(true);
    Ok(())
}

#[cfg(test)]
mod tests;
