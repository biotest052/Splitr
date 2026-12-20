mod jobs;
mod listen;
mod models;
mod separate;
mod settings;
mod setup;

use gpui::{Context, Div, ExternalPaths, FontWeight, Window, div, prelude::*, px, rgb, rgba};
use std::path::{Path, PathBuf};

use crate::app::{Desktop, Drag, InputStatus, JobFilter, JobStatus, Page, WaveState};
use crate::shortcuts::*;
use crate::widgets::*;

/// Only this many finished jobs decode their stems, newest first.
const JOBS_WITH_WAVEFORMS: usize = 20;

/// An element id built from text.
pub(crate) fn id(text: String) -> gpui::ElementId {
    gpui::SharedString::from(text).into()
}

impl Desktop {
    pub(crate) fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        cx.notify();
    }

    pub(crate) fn open_jobs(&mut self, cx: &mut Context<Self>) {
        self.page = Page::Jobs;
        // Land on the tab that has something in it.
        if !self
            .jobs
            .iter()
            .any(|job| self.job_filter.includes(&job.status))
        {
            self.job_filter = [JobFilter::Queue, JobFilter::Completed, JobFilter::Failed]
                .into_iter()
                .find(|filter| self.jobs.iter().any(|job| filter.includes(&job.status)))
                .unwrap_or(JobFilter::Queue);
        }
        cx.notify();
    }

    fn visible_audio(&self) -> Vec<PathBuf> {
        let stems = |job: &crate::app::Job| match &job.status {
            JobStatus::Completed(stems) => stems.clone(),
            _ => Vec::new(),
        };
        match self.page {
            Page::Separate => self
                .inputs
                .iter()
                .filter(|input| matches!(input.status, InputStatus::Ready(_)))
                .map(|input| input.path.clone())
                .chain(self.featured().into_iter().flat_map(stems))
                .collect(),
            Page::Jobs => self
                .jobs
                .iter()
                .rev()
                .filter(|job| self.job_filter.includes(&job.status))
                .take(JOBS_WITH_WAVEFORMS)
                .flat_map(stems)
                .collect(),
            Page::Listen => self
                .player
                .iter()
                .flat_map(|player| player.tracks.iter().map(|track| track.path.clone()))
                .collect(),
            Page::Models | Page::Settings => Vec::new(),
        }
    }

    pub(crate) fn featured(&self) -> Option<&crate::app::Job> {
        self.featured_job
            .and_then(|id| self.jobs.iter().find(|job| job.id == id))
    }

    pub(crate) fn wave(&self, path: &Path) -> Option<std::sync::Arc<splitr_core::audio::Waveform>> {
        match self.waves.get(path) {
            Some(WaveState::Ready(wave)) => Some(wave.clone()),
            _ => None,
        }
    }

    /// Seek, scrub and Shift-drag looping on a waveform that shows `view`.
    pub(crate) fn scrub(
        &self,
        path: &Path,
        view: (f32, f32),
        seconds: f64,
        cx: &mut Context<Self>,
    ) -> OnPointer {
        let entity = cx.entity();
        let path = path.to_owned();
        std::rc::Rc::new(move |along, kind, shift, _, cx| {
            let at = f64::from(view.0 + along * (view.1 - view.0)) * seconds;
            entity.update(cx, |this, cx| this.pointer_on(&path, at, kind, shift, cx));
        })
    }

    fn pointer_on(
        &mut self,
        path: &Path,
        at: f64,
        kind: Pointer,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        match kind {
            Pointer::Up => {
                self.drag = None;
                cx.notify();
                return;
            }
            Pointer::Down if self.page == Page::Listen && shift => {
                self.drag = Some(Drag::Loop(path.to_owned(), (at * 1000.) as u64));
                return;
            }
            Pointer::Down => {
                self.drag = Some(Drag::Scrub(path.to_owned()));
                let loaded = self.page == Page::Listen
                    || self
                        .player
                        .as_ref()
                        .is_some_and(|p| !p.mixer_view && p.source == path);
                if !loaded {
                    self.play_file(path, at, cx);
                    return;
                }
            }
            Pointer::Drag => {}
        }
        let drag = self.drag.clone();
        let Some(player) = &mut self.player else {
            return;
        };
        match drag {
            Some(Drag::Scrub(dragged)) if dragged == path => {
                player.seek(at);
                if kind == Pointer::Down {
                    // A plain click outside the loop ends it.
                    if player.looped.is_some_and(|(a, b)| at < a || at > b) {
                        player.looped = None;
                        player.apply();
                    }
                    player.set_playing(true);
                }
            }
            Some(Drag::Loop(dragged, anchor)) if dragged == path => {
                let anchor = anchor as f64 / 1000.;
                let (a, b) = (anchor.min(at), anchor.max(at));
                player.looped = (b - a > 0.2).then_some((a, b));
                player.apply();
                if player.looped.is_some() {
                    if !(a..b).contains(&player.position()) {
                        player.seek(a);
                    }
                    player.set_playing(true);
                }
            }
            _ => return,
        }
        cx.notify();
    }

    /// A play button and the file's waveform, with the playhead while it plays.
    pub(crate) fn file_player(
        &self,
        key: String,
        path: &Path,
        color: u32,
        cx: &mut Context<Self>,
    ) -> Div {
        let row = div().flex().items_center().gap_3().min_w_0().flex_1();
        if matches!(self.waves.get(path), Some(WaveState::Unavailable)) {
            return row.h_8().child(muted("File moved or deleted"));
        }
        let current = self
            .player
            .as_ref()
            .filter(|player| !player.mixer_view && player.source == path);
        let playing = current.is_some_and(|player| player.playing());
        let data = self.wave(path);
        let seconds = data.as_ref().map_or(0., |wave| wave.seconds);
        let time = if data.is_some() {
            clock(current.map_or(seconds, |player| player.position().min(seconds)))
        } else {
            String::new()
        };
        let wave = Wave {
            color,
            view: (0., 1.),
            played: current.map(|player| (player.position() / seconds.max(0.1)) as f32),
            looped: None,
            dimmed: false,
            data,
        };
        let dragging = self.drag == Some(Drag::Scrub(path.to_owned()));
        let scrub = self.scrub(path, (0., 1.), seconds, cx);
        let target = path.to_owned();
        row.child(
            icon_button(id(key), if playing { PAUSE } else { PLAY }, color)
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_preview(&target, cx))),
        )
        .child(waveform(wave, dragging, scrub))
        .child(muted(time).w(px(36.)).flex_shrink_0().flex().justify_end())
    }

    fn sidebar(&self, narrow: bool, cx: &mut Context<Self>) -> Div {
        let colors = theme();
        let compact = narrow || self.settings.compact_sidebar;
        let mut sidebar = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .h_full()
            .w(px(if compact { 64. } else { 208. }))
            .bg(rgb(colors.sidebar))
            .border_r_1()
            .border_color(rgba(colors.hairline))
            .px_3()
            .py_4()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .h_8()
                    .px_3()
                    .mb_4()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(mark(1.))
                    .when(!compact, |brand| brand.child("SPLITR")),
            );
        let pending = self
            .jobs
            .iter()
            .filter(|job| JobFilter::Queue.includes(&job.status))
            .count();
        let nav = |name: &'static str, selected: bool| {
            focusable(div().id(name))
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .h_9()
                .cursor_pointer()
                .rounded_lg()
                .text_sm()
                .when(selected, |row| row.bg(rgb(colors.raised)))
                .text_color(rgb(if selected {
                    colors.text
                } else {
                    colors.secondary
                }))
                .hover(|style| style.bg(rgb(colors.raised)))
        };
        for (page, name, lines) in [
            (Page::Separate, "Separate", SPLIT),
            (Page::Models, "Models", LAYERS),
            (Page::Jobs, "Jobs", LIST),
            (Page::Settings, "Settings", SLIDERS),
        ] {
            // The mixer is reached from a job.
            let selected = self.page == page || (self.page == Page::Listen && page == Page::Jobs);
            let tint = if selected { colors.text } else { colors.muted };
            sidebar = sidebar.child(
                nav(name, selected)
                    .child(icon(lines, tint, 1.))
                    .when(!compact, |row| row.child(div().flex_1().child(name)))
                    .when(!compact && page == Page::Jobs && pending > 0, |row| {
                        row.child(muted(pending.to_string()))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if page == Page::Jobs {
                            this.open_jobs(cx);
                        } else {
                            this.show(page, cx);
                        }
                    })),
            );
        }
        sidebar.child(div().flex_1()).when(!narrow, |sidebar| {
            sidebar.child(
                nav("sidebar-width", false)
                    .child(icon(
                        if compact { EXPAND } else { COLLAPSE },
                        colors.muted,
                        1.,
                    ))
                    .when(!compact, |row| row.child("Collapse"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings.compact_sidebar = !this.settings.compact_sidebar;
                        this.save_settings(cx);
                    })),
            )
        })
    }

    /// Acts on the loaded audio, else on the first file on screen.
    fn play_pause(&mut self, cx: &mut Context<Self>) {
        let listening = self.page == Page::Listen;
        if let Some(player) = self
            .player
            .as_mut()
            .filter(|player| !player.mixer_view || listening)
        {
            let playing = player.playing();
            player.set_playing(!playing);
            cx.notify();
        } else if let Some(path) = self
            .visible_audio()
            .into_iter()
            .find(|path| self.wave(path).is_some())
        {
            self.toggle_preview(&path, cx);
        }
    }

    fn skip(&mut self, seconds: f64, cx: &mut Context<Self>) {
        if let Some(player) = &mut self.player {
            let at = player.position() + seconds;
            player.seek(at);
            cx.notify();
        }
    }

    pub(crate) fn toggle_original(&mut self, cx: &mut Context<Self>) {
        if let Some(player) = self.player.as_mut().filter(|p| p.mixer_view)
            && player.tracks.iter().any(|track| track.stem.is_empty())
        {
            player.original = !player.original;
            player.apply();
            cx.notify();
        }
    }

    /// Escape closes one thing at a time.
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.focused(cx).as_ref() != Some(&self.focus) {
            window.focus(&self.focus, cx);
        } else if self.show_model_picker {
            self.show_model_picker = false;
        } else if self.page == Page::Listen {
            match &mut self.player {
                Some(player) if player.looped.is_some() => {
                    player.looped = None;
                    player.apply();
                }
                _ => {
                    self.player = None;
                    self.open_jobs(cx);
                }
            }
        } else if self.player.is_some() {
            self.player = None;
        } else {
            self.notice = None;
        }
        cx.notify();
    }
}

impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.needs_setup() {
            return self.setup_screen(cx);
        }
        // Shortcuts are dispatched along the focus path, so something must hold focus.
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        // A mixer that was left behind should not keep playing unseen.
        if self.page != Page::Listen && self.player.as_ref().is_some_and(|p| p.mixer_view) {
            self.player = None;
        }
        self.load_waveforms(self.visible_audio(), cx);
        let colors = theme();
        let narrow = window.viewport_size().width < px(760.);
        let (heading, body) = match self.page {
            Page::Separate => ("Separate", self.separate_page(cx)),
            Page::Models => ("Models", self.models_page(cx)),
            Page::Jobs => ("Jobs", self.jobs_page(cx)),
            Page::Listen => ("Listen", self.listen_page(cx)),
            Page::Settings => ("Settings", self.settings_page(cx)),
        };
        let width = px(if self.page == Page::Listen {
            1200.
        } else {
            880.
        });
        let side = px(if narrow { 16. } else { 32. });
        div()
            .relative()
            .size_full()
            .font_family("IBM Plex Sans")
            .flex()
            .track_focus(&self.focus)
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &OpenFiles, _, cx| {
                this.page = Page::Separate;
                this.browse_audio(false, cx);
            }))
            .on_action(cx.listener(|this, _: &Start, _, cx| {
                if this.page == Page::Separate {
                    this.queue_inputs(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PlayPause, _, cx| this.play_pause(cx)))
            .on_action(cx.listener(|this, _: &SeekBack, _, cx| this.skip(-5., cx)))
            .on_action(cx.listener(|this, _: &SeekForward, _, cx| this.skip(5., cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom(0.5, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom(2., cx)))
            .on_action(cx.listener(|this, _: &Original, _, cx| this.toggle_original(cx)))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.dismiss(window, cx)))
            .on_action(cx.listener(|this, _: &ShowSeparate, _, cx| this.show(Page::Separate, cx)))
            .on_action(cx.listener(|this, _: &ShowModels, _, cx| this.show(Page::Models, cx)))
            .on_action(cx.listener(|this, _: &ShowJobs, _, cx| this.open_jobs(cx)))
            .on_action(cx.listener(|this, _: &ShowSettings, _, cx| this.show(Page::Settings, cx)))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                this.settings.compact_sidebar = !this.settings.compact_sidebar;
                this.save_settings(cx);
            }))
            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
            .bg(rgb(colors.background))
            .text_color(rgb(colors.text))
            .on_drop(cx.listener(|this, files: &ExternalPaths, _, cx| {
                this.page = Page::Separate;
                this.add_paths(files.paths().to_vec(), cx)
            }))
            .child(self.sidebar(narrow, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(
                        div()
                            .id("workspace")
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .overflow_y_scroll()
                            .child(
                                div()
                                    .mx_auto()
                                    .w_full()
                                    .max_w(width)
                                    .px(side)
                                    .py_6()
                                    .flex()
                                    .flex_col()
                                    .gap_4()
                                    .child(div().text_2xl().child(heading))
                                    .when_some(self.notice.clone(), |page, notice| {
                                        page.child(
                                            panel()
                                                .flex()
                                                .flex_wrap()
                                                .gap_3()
                                                .justify_between()
                                                .items_start()
                                                .p_4()
                                                .child(muted(notice).min_w(px(200.)).flex_1())
                                                .child(
                                                    button("dismiss", "Dismiss", Tone::Quiet)
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.notice = None;
                                                            cx.notify();
                                                        })),
                                                ),
                                        )
                                    })
                                    .child(body),
                            ),
                    )
                    .when(self.page == Page::Separate, |workspace| {
                        workspace.child(
                            div()
                                .border_t_1()
                                .border_color(rgba(colors.hairline))
                                .child(
                                    self.start_bar(cx)
                                        .mx_auto()
                                        .w_full()
                                        .max_w(width)
                                        .px(side)
                                        .py_3(),
                                ),
                        )
                    }),
            )
            .when_some(self.toast, |root, (message, _)| root.child(toast(message)))
    }
}
