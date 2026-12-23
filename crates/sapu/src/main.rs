#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod clean;
mod disk;
mod shell;
mod status;
#[cfg(test)]
mod tests;
mod ui;

use gpui_kit::component::{Theme, TitleBar};
use gpui_kit::*;
use sapu_core::Engine;
use shell::Shell;

fn main() {
    gpui_kit::application().with_assets(ui::Assets).with_quit_mode(QuitMode::LastWindowClosed).run(|cx| {
        gpui_kit::init(cx);
        shell::init(cx);
        Theme::sync_system_appearance(None, cx);

        let bounds = Bounds::centered(None, size(px(980.), px(660.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(760.), px(480.))),
            app_id: Some("cc.arsyad.sapu".into()),
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            window.set_window_title("Sapu");
            cx.new(|cx| Shell::new(Engine::bundled(), window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
