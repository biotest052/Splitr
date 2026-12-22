//! Design tokens and the small pieces every page is built from.
//!
//! Surfaces are neutral graphite. Colour belongs to the audio: amber is the
//! vocal stem and teal is the instrumental stem, everywhere they appear.

use gpui::{
    Animation, AnimationExt, App, CursorStyle, DispatchPhase, Div, FontWeight, HitboxBehavior,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Rgba, SharedString, Stateful,
    Window, canvas, div, fill, prelude::*, px, rgb, rgba,
};
use std::{
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};

use splitr_core::audio::Waveform;

pub struct Theme {
    pub background: u32,
    pub sidebar: u32,
    pub card: u32,
    pub raised: u32,
    pub hover: u32,
    pub hairline: u32,
    pub text: u32,
    pub secondary: u32,
    pub muted: u32,
    pub primary_hover: u32,
    pub error: u32,
    /// Vocals, instrumental, drums, bass, guitar, piano, other.
    stems: [u32; 7],
}

const DARK: Theme = Theme {
    background: 0x141415,
    sidebar: 0x0f0f10,
    card: 0x19191b,
    raised: 0x232325,
    hover: 0x2b2b2e,
    hairline: 0xededed14,
    text: 0xededed,
    secondary: 0xa1a1a6,
    muted: 0x85858b,
    primary_hover: 0xd4d4d6,
    error: 0xe5686c,
    stems: [
        0xf0a35c, 0x5cc4b4, 0xe0718f, 0x8b9ff0, 0x9fc46a, 0xc792d6, 0xa1a1a6,
    ],
};

const LIGHT: Theme = Theme {
    background: 0xf7f7f8,
    sidebar: 0xededee,
    card: 0xffffff,
    raised: 0xececee,
    hover: 0xe2e2e5,
    hairline: 0x17171718,
    text: 0x171717,
    secondary: 0x525252,
    muted: 0x6b6b70,
    primary_hover: 0x3a3a3c,
    error: 0xc4262b,
    stems: [
        0xa85a0c, 0x0f766e, 0xb0305a, 0x3b51b5, 0x4a7019, 0x8535a0, 0x525252,
    ],
};

static LIGHT_THEME: AtomicBool = AtomicBool::new(false);

pub fn set_light(light: bool) {
    LIGHT_THEME.store(light, Relaxed);
}

pub fn theme() -> &'static Theme {
    if LIGHT_THEME.load(Relaxed) {
        &LIGHT
    } else {
        &DARK
    }
}

/// The hue of a stem; neutral for the original.
pub fn stem_color(stem: &str) -> u32 {
    let colors = theme();
    let names = [
        "Vocals",
        "Instrumental",
        "Drums",
        "Bass",
        "Guitar",
        "Piano",
        "Other",
    ];
    names
        .iter()
        .position(|&name| name == stem)
        .map_or(colors.secondary, |index| colors.stems[index])
}

pub type Lines = &'static [&'static [(f32, f32)]];

pub const SPLIT: Lines = &[
    &[(1., 8.), (5., 8.), (10., 3.), (15., 3.)],
    &[(5., 8.), (10., 13.), (15., 13.)],
];
pub const LIST: Lines = &[
    &[(2., 3.), (14., 3.), (14., 13.), (2., 13.), (2., 3.)],
    &[(5., 6.), (11., 6.)],
    &[(5., 10.), (11., 10.)],
];
pub const SLIDERS: Lines = &[
    &[(2., 4.), (5., 4.)],
    &[(8., 4.), (14., 4.)],
    &[(5., 2.), (5., 6.)],
    &[(2., 12.), (9., 12.)],
    &[(12., 12.), (14., 12.)],
    &[(9., 10.), (9., 14.)],
];
pub const COLLAPSE: Lines = &[&[(10., 4.), (6., 8.), (10., 12.)]];
pub const EXPAND: Lines = &[&[(6., 4.), (10., 8.), (6., 12.)]];
pub const PLAY: Lines = &[&[(5., 3.), (13., 8.), (5., 13.), (5., 3.)]];
pub const PAUSE: Lines = &[&[(6., 3.), (6., 13.)], &[(10., 3.), (10., 13.)]];
pub const CHEVRON: Lines = &[&[(4., 6.), (8., 10.), (12., 6.)]];
pub const CHECK: Lines = &[&[(3., 8.5), (6.5, 12.), (13., 4.5)]];
pub const FOLDER: Lines = &[&[
    (2., 4.),
    (6., 4.),
    (8., 6.),
    (14., 6.),
    (14., 13.),
    (2., 13.),
    (2., 4.),
]];
pub const CLOSE: Lines = &[&[(4., 4.), (12., 12.)], &[(12., 4.), (4., 12.)]];

/// A line icon on a 16px grid, scaled by `scale`.
pub fn icon(lines: Lines, color: u32, scale: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let at = |(x, y): (f32, f32)| bounds.origin + gpui::point(px(x * scale), px(y * scale));
            let mut path = gpui::PathBuilder::stroke(px(1.5));
            for line in lines {
                if let Some((&start, rest)) = line.split_first() {
                    path.move_to(at(start));
                    for &point in rest {
                        path.line_to(at(point));
                    }
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(color));
            }
        },
    )
    .size(px(16. * scale))
    .flex_shrink_0()
}

/// The mark: one source line that leaves as a vocal line and an instrumental line.
pub fn mark(scale: f32) -> Div {
    div()
        .relative()
        .size(px(16. * scale))
        .flex_shrink_0()
        .child(div().absolute().child(icon(
            &[&[(1., 8.), (5., 8.), (10., 3.), (15., 3.)]],
            stem_color("Vocals"),
            scale,
        )))
        .child(div().absolute().child(icon(
            &[&[(5., 8.), (10., 13.), (15., 13.)]],
            stem_color("Instrumental"),
            scale,
        )))
}

pub fn panel() -> Div {
    let colors = theme();
    div()
        .min_w_0()
        .rounded_xl()
        .border_1()
        .border_color(rgba(colors.hairline))
        .bg(rgb(colors.card))
}

pub fn label(text: impl Into<SharedString>, color: u32) -> Div {
    div()
        .min_w_0()
        .text_sm()
        .text_color(rgb(color))
        .child(text.into())
}

pub fn muted(text: impl Into<SharedString>) -> Div {
    label(text, theme().muted)
}

/// A file or model name: one line, cut off rather than wrapped.
pub fn title(text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .truncate()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Primary,
    Secondary,
    Quiet,
}

/// Makes an element reachable with Tab and visibly focused.
pub fn focusable(element: Stateful<Div>) -> Stateful<Div> {
    element
        .tab_index(0)
        .key_context("Control")
        .border_1()
        .border_color(rgba(0))
        .focus_visible(|style| style.border_color(rgb(theme().secondary)))
}

fn control(id: impl Into<gpui::ElementId>, tone: Tone) -> Stateful<Div> {
    let colors = theme();
    let (background, ink, hover) = match tone {
        Tone::Primary => (
            rgb(colors.text),
            colors.background,
            rgb(colors.primary_hover),
        ),
        Tone::Secondary => (rgb(colors.raised), colors.text, rgb(colors.hover)),
        Tone::Quiet => (rgba(0), colors.secondary, rgb(colors.hover)),
    };
    focusable(div().id(id))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h_8()
        .gap_2()
        .rounded_lg()
        .px_3()
        .cursor_pointer()
        .text_sm()
        .bg(background)
        .text_color(rgb(ink))
        .hover(move |style| style.bg(hover))
        .active(|style| style.opacity(0.8))
}

pub fn button(
    id: impl Into<gpui::ElementId>,
    text: impl Into<SharedString>,
    tone: Tone,
) -> Stateful<Div> {
    control(id, tone).child(text.into())
}

pub fn icon_button(id: impl Into<gpui::ElementId>, lines: Lines, color: u32) -> Stateful<Div> {
    control(id, Tone::Secondary)
        .w_8()
        .px_0()
        .child(icon(lines, color, 1.))
}

/// The track that holds a row of `segment`s.
pub fn segments() -> Div {
    let colors = theme();
    div()
        .flex()
        .flex_wrap()
        .gap_1()
        .p_1()
        .rounded_xl()
        .bg(rgb(colors.background))
        .border_1()
        .border_color(rgba(colors.hairline))
}

pub fn segment(id: impl Into<gpui::ElementId>, selected: bool) -> Stateful<Div> {
    control(
        id,
        if selected {
            Tone::Secondary
        } else {
            Tone::Quiet
        },
    )
    .h(px(28.))
}

/// One labelled line in a settings panel; labels share a column.
pub fn row(name: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .min_h(px(56.))
        .px_4()
        .py_2()
        .child(label(name, theme().secondary).w(px(72.)).flex_shrink_0())
}

pub fn keycap(text: &'static str) -> Div {
    let colors = theme();
    div()
        .px_2()
        .rounded_md()
        .border_1()
        .border_color(rgba(colors.hairline))
        .bg(rgb(colors.raised))
        .text_xs()
        .text_color(rgb(colors.secondary))
        .child(text)
}

pub fn divider() -> Div {
    div().h(px(1.)).w_full().bg(rgba(theme().hairline))
}

pub fn clock(seconds: f64) -> String {
    let seconds = seconds.max(0.) as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

pub fn bytes(count: u64) -> String {
    if count >= 1_000_000_000 {
        format!("{:.1} GB", count as f64 / 1e9)
    } else {
        format!("{:.0} MB", count as f64 / 1e6)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pointer {
    Down,
    Drag,
    Up,
}

/// Pointer position along an element, 0..=1, with whether Shift is held.
pub type OnPointer = Rc<dyn Fn(f32, Pointer, bool, &mut Window, &mut App)>;

/// A canvas that reports presses, and drags while `dragging` is set.
fn pointer_canvas(
    dragging: bool,
    enabled: bool,
    on: OnPointer,
    paint: impl FnOnce(gpui::Bounds<gpui::Pixels>, &mut Window) + 'static,
) -> gpui::Canvas<gpui::Hitbox> {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, _| {
            paint(bounds, window);
            if !enabled {
                return;
            }
            window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
            let along =
                move |x: gpui::Pixels| ((x - bounds.origin.x) / bounds.size.width).clamp(0., 1.);
            let down = on.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble
                    && event.button == MouseButton::Left
                    && hitbox.is_hovered(window)
                {
                    let shift = event.modifiers.shift;
                    down(along(event.position.x), Pointer::Down, shift, window, cx);
                }
            });
            if !dragging {
                return;
            }
            let moved = on.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble {
                    let kind = if event.pressed_button == Some(MouseButton::Left) {
                        Pointer::Drag
                    } else {
                        Pointer::Up
                    };
                    moved(along(event.position.x), kind, false, window, cx);
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble {
                    on(along(event.position.x), Pointer::Up, false, window, cx);
                }
            });
        },
    )
}

pub struct Wave {
    pub data: Option<Arc<Waveform>>,
    pub color: u32,
    /// Visible part of the file, as fractions.
    pub view: (f32, f32),
    /// Playhead and loop, as fractions of the whole file.
    pub played: Option<f32>,
    pub looped: Option<(f32, f32)>,
    pub dimmed: bool,
}

/// Bars for a decoded file; dims what has not been heard yet.
pub fn waveform(wave: Wave, dragging: bool, on: OnPointer) -> impl IntoElement {
    let enabled = wave.data.is_some();
    pointer_canvas(dragging, enabled, on, move |bounds, window| {
        const STEP: f32 = 3.;
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        let bars = (width / STEP) as usize;
        let (from, to) = wave.view;
        let span = (to - from).max(f32::EPSILON);
        if let Some((a, b)) = wave.looped {
            let a = ((a - from) / span).clamp(0., 1.);
            let b = ((b - from) / span).clamp(0., 1.);
            window.paint_quad(fill(
                gpui::Bounds::new(
                    bounds.origin + gpui::point(px(a * width), px(0.)),
                    gpui::size(px((b - a) * width), px(height)),
                ),
                rgba(theme().hairline),
            ));
        }
        let loudest = wave.data.as_ref().map_or(1., |data| {
            // A near-silent stem stays visibly near-silent.
            data.peaks.iter().copied().fold(0.1, f32::max)
        });
        for bar in 0..bars {
            let at = |bar: usize| from + span * bar as f32 / bars as f32;
            let peak = wave.data.as_ref().map_or(0., |data| {
                let count = data.peaks.len();
                let first = ((at(bar) * count as f32) as usize).min(count - 1);
                let last = ((at(bar + 1) * count as f32) as usize).clamp(first + 1, count);
                data.peaks[first..last].iter().copied().fold(0., f32::max)
            });
            let size = (peak / loudest * height).max(2.);
            let mut ink: Rgba = rgb(wave.color);
            if wave.data.is_none() || wave.dimmed {
                ink.a = 0.25;
            } else if wave.played.is_some_and(|played| at(bar) > played) {
                ink.a = 0.4;
            }
            window.paint_quad(fill(
                gpui::Bounds::new(
                    bounds.origin + gpui::point(px(bar as f32 * STEP), px((height - size) / 2.)),
                    gpui::size(px(2.), px(size)),
                ),
                ink,
            ));
        }
    })
    .h_10()
    .flex_1()
    .min_w_0()
}

/// A volume slider, 0..=1.
pub fn slider(value: f32, color: u32, dragging: bool, on: OnPointer) -> impl IntoElement {
    pointer_canvas(dragging, true, on, move |bounds, window| {
        let middle = bounds.origin.y + bounds.size.height / 2. - px(2.);
        let bar = |width: gpui::Pixels, color: u32| {
            fill(
                gpui::Bounds::new(
                    gpui::point(bounds.origin.x, middle),
                    gpui::size(width, px(4.)),
                ),
                rgb(color),
            )
        };
        window.paint_quad(bar(bounds.size.width, theme().raised));
        window.paint_quad(bar(bounds.size.width * value, color));
    })
    .w(px(56.))
    .h_8()
    .flex_shrink_0()
}

pub fn progress_bar(fraction: f32, color: u32) -> Div {
    div()
        .h_1()
        .w_full()
        .rounded_full()
        .overflow_hidden()
        .bg(rgb(theme().raised))
        .child(
            div()
                .h_full()
                .w(gpui::relative(fraction.clamp(0., 1.)))
                .bg(rgb(color)),
        )
}

pub fn activity_bar(id: impl Into<gpui::ElementId>, color: u32) -> Div {
    const BAND_WIDTH: f32 = 0.25;
    div()
        .relative()
        .h_1()
        .w_full()
        .rounded_full()
        .overflow_hidden()
        .bg(rgb(theme().raised))
        .child(
            div()
                .absolute()
                .top_0()
                .h_full()
                .w(gpui::relative(BAND_WIDTH))
                .bg(rgb(color))
                .with_animation(
                    id,
                    Animation::new(Duration::from_millis(2000))
                        .repeat()
                        .with_max_fps(30.),
                    |band, position| {
                        band.left(gpui::relative(position * (1. + BAND_WIDTH) - BAND_WIDTH))
                    },
                ),
        )
}

pub fn toast(message: &'static str) -> Div {
    panel()
        .absolute()
        .top_4()
        .right_4()
        .bg(rgb(theme().raised))
        .shadow_md()
        .px_4()
        .py_2()
        .text_sm()
        .child(message)
}

/// What a stepper button does when pressed.
pub type Handler = Box<dyn Fn(&mut Window, &mut App) + 'static>;

/// A value with minus and plus buttons; `None` disables that side.
pub fn stepper(
    name: &'static str,
    value: impl Into<SharedString>,
    less: Option<Handler>,
    more: Option<Handler>,
) -> Div {
    let side = |id: String, text: &'static str, action: Option<Handler>| {
        let button = button(id, text, Tone::Secondary).w_8().px_0();
        match action {
            Some(action) => button.on_click(move |_, window, cx| action(window, cx)),
            None => button.opacity(0.35).cursor_default(),
        }
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(side(format!("{name}-less"), "\u{2212}", less))
        .child(
            div()
                .w(px(72.))
                .text_center()
                .text_sm()
                .text_color(rgb(theme().text))
                .child(value.into()),
        )
        .child(side(format!("{name}-more"), "+", more))
}

static BANNER_HOT: AtomicBool = AtomicBool::new(false);

/// The logo drawn wide: one line that splits into a vocal line and an
/// instrumental line. A dot field lights up under the pointer and the split
/// follows it while it is over the banner.
pub fn split_banner() -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, _| {
            let colors = theme();
            let hovered = hitbox.is_hovered(window);
            let (width, tall) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
            let pointer = hovered.then(|| {
                let at = window.mouse_position();
                (
                    (at.x - bounds.origin.x).as_f32(),
                    (at.y - bounds.origin.y).as_f32(),
                )
            });
            let (along, across) = pointer.map_or((0.62, 0.5), |(x, y)| {
                ((x / width).clamp(0.45, 0.9), (y / tall).clamp(0., 1.))
            });
            // Dots, brighter close to the pointer.
            let ink = colors.text << 8;
            let gap = 16.;
            let mut y = gap * 0.5;
            while y < tall {
                let mut x = gap * 0.5;
                while x < width {
                    let near = pointer.map_or(0., |(px_, py)| {
                        let d = ((x - px_).powi(2) + (y - py).powi(2)).sqrt();
                        (1. - d / 110.).max(0.)
                    });
                    let alpha = 0x12 + (near * near * 0x70 as f32) as u32;
                    window.paint_quad(fill(
                        gpui::Bounds::new(
                            bounds.origin + gpui::point(px(x - 1.), px(y - 1.)),
                            gpui::size(px(2.), px(2.)),
                        ),
                        rgba(ink | alpha),
                    ));
                    x += gap;
                }
                y += gap;
            }
            let start = width * 0.3;
            let middle = tall * 0.5;
            let spread = tall * (0.2 + 0.14 * (1. - (across - 0.5).abs() * 2.));
            let lean = (across - 0.5) * tall * 0.2;
            let smooth = |t: f32| t * t * (3. - 2. * t);
            for (stem, direction) in [("Vocals", -1.), ("Instrumental", 1.)] {
                let color = stem_color(stem);
                // A wide faint stroke under a sharp one reads as a glow.
                for (stroke, alpha) in [(9., 0x1f), (5., 0x33), (2.5, 0xff)] {
                    let mut path = gpui::PathBuilder::stroke(px(stroke));
                    let steps = 96;
                    for step in 0..=steps {
                        let t = step as f32 / steps as f32;
                        let x = start + (width - start) * t;
                        let apart = smooth(((x / width - along) / 0.28).clamp(0., 1.));
                        let point = bounds.origin
                            + gpui::point(
                                px(x),
                                px(middle + lean * apart + direction * spread * apart),
                            );
                        if step == 0 {
                            path.move_to(point);
                        } else {
                            path.line_to(point);
                        }
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, rgba((color << 8) | alpha));
                    }
                }
            }
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, _| {
                if phase == DispatchPhase::Bubble {
                    let now = hitbox.is_hovered(window);
                    // Redraw while inside, and once more on leaving.
                    if now || BANNER_HOT.swap(now, Relaxed) {
                        BANNER_HOT.store(now, Relaxed);
                        window.refresh();
                    }
                }
            });
        },
    )
    .size_full()
}

/// A box that is ticked or not, with its label.
pub fn checkbox(id: impl Into<gpui::ElementId>, text: &'static str, on: bool) -> Stateful<Div> {
    let colors = theme();
    focusable(div().id(id))
        .flex()
        .items_center()
        .gap_2()
        .h(px(28.))
        .px_1()
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(rgb(theme().hover)))
        .child(
            div()
                .size_4()
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .border_1()
                .border_color(rgb(if on { colors.text } else { colors.muted }))
                .bg(rgb(if on { colors.text } else { colors.background }))
                .when(on, |b| b.child(icon(CHECK, colors.background, 0.75))),
        )
        .child(div().text_sm().child(text))
}

/// A round choice that is on or off, with its label.
pub fn radio(id: impl Into<gpui::ElementId>, text: &'static str, on: bool) -> Stateful<Div> {
    let colors = theme();
    focusable(div().id(id))
        .flex()
        .items_center()
        .gap_2()
        .h(px(28.))
        .px_1()
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(rgb(theme().hover)))
        .child(
            div()
                .size_4()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_1()
                .border_color(rgb(if on { colors.text } else { colors.muted }))
                .when(on, |b| {
                    b.child(div().size_2().rounded_full().bg(rgb(colors.text)))
                }),
        )
        .child(div().text_sm().child(text))
}
