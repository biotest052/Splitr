use gpui::{Context, Div, div, prelude::*, px};

use super::{id, jobs::drag_handle};
use crate::app::{Desktop, Drag, WaveState, filename};
use crate::widgets::*;

impl Desktop {
    fn lane(&self, index: usize, cx: &mut Context<Self>) -> Div {
        let colors = theme();
        let Some(player) = &self.player else {
            return div();
        };
        let track = &player.tracks[index];
        let color = stem_color(&track.stem);
        let is_original = track.stem.is_empty();
        let data = self.wave(&track.path);
        let seconds = data.as_ref().map_or(0., |wave| wave.seconds);
        let soloed = player.tracks.iter().any(|t| t.solo);
        let fraction = |at: f64| (at / seconds.max(0.1)) as f32;
        let wave = Wave {
            color,
            view: player.view,
            played: Some(fraction(player.position())),
            looped: player.looped.map(|(a, b)| (fraction(a), fraction(b))),
            dimmed: !player.audible(track, soloed),
            data,
        };
        let dragging = matches!(
            &self.drag,
            Some(Drag::Scrub(path) | Drag::Loop(path, _)) if path == &track.path
        );
        let scrub = self.scrub(&track.path, player.view, seconds, cx);
        let toggle = |name: &'static str, on: bool| {
            segment(id(format!("{name}-{index}")), on)
                .w_8()
                .px_0()
                .child(name)
        };
        let entity = cx.entity();
        let volume: OnPointer = std::rc::Rc::new(move |along, kind, _, _, cx| {
            entity.update(cx, |this, cx| {
                this.drag = (kind != Pointer::Up).then_some(Drag::Volume(index));
                if let Some(player) = &mut this.player
                    && kind != Pointer::Up
                {
                    player.tracks[index].volume = along;
                    player.apply();
                }
                cx.notify();
            });
        });
        let name = if is_original {
            label(track.label.clone(), colors.secondary)
                .truncate()
                .into_any_element()
        } else {
            drag_handle(
                format!("lane-drag-{index}"),
                track.label.clone(),
                &track.stem,
                track.path.clone(),
            )
            .into_any_element()
        };
        let mut controls = div().flex().items_center().gap_1();
        if !is_original {
            controls = controls
                .child(
                    toggle("M", track.muted).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(player) = &mut this.player {
                            player.tracks[index].muted ^= true;
                            player.apply();
                            cx.notify();
                        }
                    })),
                )
                .child(
                    toggle("S", track.solo).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(player) = &mut this.player {
                            player.tracks[index].solo ^= true;
                            player.apply();
                            cx.notify();
                        }
                    })),
                );
        }
        controls = controls.child(slider(
            track.volume,
            color,
            self.drag == Some(Drag::Volume(index)),
            volume,
        ));
        panel()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .w(px(184.))
                    .flex_shrink_0()
                    .child(name)
                    .child(controls),
            )
            .child(
                if matches!(self.waves.get(&track.path), Some(WaveState::Unavailable)) {
                    muted("Could not read this file")
                        .flex_1()
                        .into_any_element()
                } else {
                    waveform(wave, dragging, scrub).into_any_element()
                },
            )
    }

    pub(super) fn listen_page(&self, cx: &mut Context<Self>) -> Div {
        let colors = theme();
        let Some(player) = &self.player else {
            return panel()
                .p_4()
                .child(muted("Open a finished job and choose Listen"));
        };
        let length = self.player_length().unwrap_or(0.);
        let loading = player.engine.is_none();
        let mut facts = vec![clock(length)];
        if let Some(wave) = self.wave(&player.source) {
            facts.extend(wave.bpm.map(|bpm| format!("≈{bpm} BPM")));
            facts.extend(wave.key.as_ref().map(|key| format!("≈{key}")));
        }
        let has_original = player.tracks.iter().any(|track| track.stem.is_empty());
        let (from, to) = player.view;
        let mut transport = panel()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .p_3()
            .child(
                icon_button(
                    "transport",
                    if player.playing() { PAUSE } else { PLAY },
                    colors.text,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(player) = &mut this.player {
                        let playing = player.playing();
                        player.set_playing(!playing);
                        cx.notify();
                    }
                })),
            )
            .child(
                label(
                    if loading {
                        "Loading…".into()
                    } else {
                        format!("{} / {}", clock(player.position()), clock(length))
                    },
                    colors.text,
                )
                .w(px(88.)),
            );
        if has_original {
            transport = transport.child(segments().children(
                [(false, "Stems"), (true, "Original")].map(|(original, name)| {
                    segment(name, player.original == original)
                        .child(name)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.player.as_ref().is_some_and(|p| p.original != original) {
                                this.toggle_original(cx);
                            }
                        }))
                }),
            ));
        }
        transport = transport.child(div().flex_1());
        if player.looped.is_some() {
            transport = transport.child(button("end-loop", "End loop", Tone::Secondary).on_click(
                cx.listener(|this, _, _, cx| {
                    if let Some(player) = &mut this.player {
                        player.looped = None;
                        player.apply();
                        cx.notify();
                    }
                }),
            ));
        }
        if to - from < 0.999 {
            transport = transport
                .child(
                    button("pan-left", "‹", Tone::Quiet)
                        .on_click(cx.listener(|this, _, _, cx| this.pan(-0.5, cx))),
                )
                .child(
                    button("pan-right", "›", Tone::Quiet)
                        .on_click(cx.listener(|this, _, _, cx| this.pan(0.5, cx))),
                );
        }
        transport = transport
            .child(
                button("zoom-out", "−", Tone::Secondary)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom(2., cx))),
            )
            .child(
                button("zoom-in", "+", Tone::Secondary)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom(0.5, cx))),
            );
        let mut page = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(title(filename(&player.source)))
                    .child(muted(facts.join(" · "))),
            )
            .child(transport);
        for index in 0..player.tracks.len() {
            page = page.child(self.lane(index, cx));
        }
        page.child(muted(format!(
            "Click or drag to scrub · Shift-drag to loop · showing {}–{}",
            clock(f64::from(from) * length),
            clock(f64::from(to) * length)
        )))
    }
}
