#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod input;
mod player;
mod shortcuts;
mod ui;
mod widgets;

use app::Desktop;
use gpui::{App, AppContext, Bounds, TaskExt, WindowBounds, WindowOptions, px, size};
use std::borrow::Cow;

fn main() {
    tracing_subscriber::fmt().init();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Could not start the background runtime");
    let handle = runtime.handle().clone();
    // Files passed on the command line, or through "Open with", are added on launch.
    let files: Vec<std::path::PathBuf> = std::env::args_os()
        .skip(1)
        .filter_map(|argument| std::path::absolute(argument).ok())
        .collect();
    gpui_platform::application().run(move |cx: &mut App| {
        let fonts = [
            Cow::Borrowed(
                include_bytes!("../../../resources/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf")
                    .as_slice(),
            ),
            Cow::Borrowed(
                include_bytes!("../../../resources/fonts/ibm-plex-sans/IBMPlexSans-SemiBold.ttf")
                    .as_slice(),
            ),
        ];
        if let Err(error) = cx.text_system().add_fonts(fonts.into()) {
            tracing::warn!(%error, "Could not load bundled fonts");
        }
        shortcuts::bind(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1080.), px(740.)),
                cx,
            ))),
            window_min_size: Some(size(px(540.), px(420.))),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("SPLITR".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        cx.open_window(options, |window, cx| {
            let desktop = cx.new(|cx| {
                let mut desktop = Desktop::new(handle, cx);
                if !files.is_empty() {
                    desktop.add_paths(files, cx);
                }
                desktop
            });
            let closing = desktop.downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                closing
                    .update(cx, |desktop, cx| desktop.may_close(window, cx))
                    .unwrap_or(true)
            });
            desktop
        })
        .detach_and_log_err(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
