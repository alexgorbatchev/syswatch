//! The syswatch desktop app: the Dense view in GPUI.
//!
//! - [`monitor`] owns the sampled data, independent of any window,
//! - [`dense`] is the window's view tree over it,
//! - [`components`] are the pieces panels are built from: a framed panel, dot
//!   graphs, meters and rules,
//! - [`theme`] and [`metrics`] resolve tones to colours and cells to pixels.
//!
//! Panel contents come from [`syswatch_core::dense`] and
//! [`syswatch_core::procs`]; nothing here computes a statistic.

use std::borrow::Cow;

use anyhow::Context as _;
use gpui::{
    actions, px, size, App, AppContext as _, Bounds, KeyBinding, Menu, MenuItem, Pixels,
    SharedString, Size, TitlebarOptions, WindowAppearance, WindowBounds, WindowOptions,
};

pub mod command;
pub mod components;
pub mod dense;
pub mod metrics;
pub mod monitor;
pub mod theme;

use dense::DenseView;
use monitor::Monitor;
use theme::Theme;

/// The bundled font: Maple Mono, as in t3code-rust, with the Nerd Font icons
/// process rows use, so no font has to be installed.
pub const FONT: &str = "Maple Mono Normal NF";

const TICK_MS: u64 = 1000;
const WINDOW_SIZE: Size<Pixels> = size(px(1400.), px(940.));
const WINDOW_MIN_SIZE: Size<Pixels> = size(px(640.), px(400.));
/// No smaller than any desktop title bar.
const TITLE_BAR: Pixels = px(40.);

actions!(syswatch, [Quit]);

/// Make fonts and the theme available to views.
pub fn init(cx: &mut App) -> anyhow::Result<()> {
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
    let theme = Theme::dark();
    init_ely(cx)?;
    theme.apply_to_ely(cx);
    cx.set_global(theme);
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

/// The window opens at its preferred size where the display has room for it
/// and its title bar.
fn opening_size(display: Size<Pixels>) -> Size<Pixels> {
    let room = size(display.width, display.height - TITLE_BAR);
    WINDOW_SIZE.min(&room).max(&WINDOW_MIN_SIZE)
}

/// Open the app's window over live samples.
pub fn launch(cx: &mut App) -> anyhow::Result<()> {
    init(cx)?;
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
    // macOS names the first menu after the application.
    cx.set_menus([Menu::new("SysWatch").items([MenuItem::action("Quit SysWatch", Quit)])]);
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
    let monitor = cx.new(|cx| Monitor::live(TICK_MS, cx));
    // The title bar and borders match the window, whatever the system theme.
    cx.set_window_appearance(Some(WindowAppearance::Dark));
    let bounds = match cx.primary_display() {
        // Only the size of the visible area is used: its position is wrong on
        // macOS when the Dock and the menu bar differ in height.
        Some(display) => Bounds::centered_at(
            display.bounds().center(),
            opening_size(display.visible_bounds().size),
        ),
        None => Bounds::centered(None, WINDOW_SIZE, cx),
    };
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(WINDOW_MIN_SIZE),
            titlebar: Some(TitlebarOptions {
                title: Some(SharedString::from("syswatch")),
                ..Default::default()
            }),
            app_id: Some("syswatch".into()),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| DenseView::new(monitor, window, cx)),
    )
    .context("open the window")?;
    cx.activate(true);
    Ok(())
}

#[cfg(test)]
mod tests;
