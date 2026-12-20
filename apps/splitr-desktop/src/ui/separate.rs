use gpui::{Context, Div, ExternalPaths, FontWeight, Stateful, div, prelude::*, px, rgb};
use splitr_core::settings::{ModelMode, Stems};

use super::id;
use crate::app::{Desktop, InputStatus, Page, all_stems_available, filename};
use crate::widgets::*;

impl Desktop {
    fn dropzone(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        // The large empty state is only for a fresh page.
        let fresh = self.inputs.is_empty() && self.featured().is_none();
        let browse = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(
                button(
                    "browse-audio",
                    if fresh { "Browse files" } else { "Add files" },
                    Tone::Secondary,
                )
                .on_click(cx.listener(|this, _, _, cx| this.browse_audio(false, cx))),
            )
            .child(
                button("browse-folder", "Add folder", Tone::Quiet)
                    .on_click(cx.listener(|this, _, _, cx| this.browse_audio(true, cx))),
            );
        let zone = panel()
            .id("audio-drop")
            .border_dashed()
            .drag_over::<ExternalPaths>(|style, _, _, _| {
                style
                    .bg(rgb(theme().raised))
                    .border_color(rgb(theme().secondary))
            });
        if fresh {
            zone.flex()
                .flex_col()
                .items_center()
                .gap_3()
                .px_4()
                .py_8()
                .child(mark(3.))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Drop a song or a folder here"),
                )
                .child(muted("WAV, FLAC, MP3, M4A, AAC, OGG, Opus or AIFF"))
                .child(browse)
        } else {
            zone.flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .px_4()
                .py_3()
                .child(muted("Drop audio here"))
                .child(browse)
        }
    }

    fn input_list(&self, cx: &mut Context<Self>) -> Div {
        let colors = theme();
        let mut list = div().flex().flex_col().gap_2();
        for input in &self.inputs {
            let number = input.id;
            let (detail, color) = match &input.status {
                InputStatus::Ready(info) => {
                    let mut parts = vec![
                        info.sample_rate.parse::<f64>().map_or_else(
                            |_| info.sample_rate.clone(),
                            |hz| format!("{} kHz", hz / 1000.),
                        ),
                        match info.channels {
                            1 => "Mono".into(),
                            2 => "Stereo".into(),
                            channels => format!("{channels} channels"),
                        },
                    ];
                    if let Some(wave) = self.wave(&input.path) {
                        parts.extend(wave.bpm.map(|bpm| format!("≈{bpm} BPM")));
                        parts.extend(wave.key.as_ref().map(|key| format!("≈{key}")));
                    }
                    (parts.join(" · "), colors.muted)
                }
                InputStatus::Inspecting => ("Reading audio…".into(), colors.muted),
                InputStatus::Invalid(error) => (error.clone(), colors.error),
            };
            list = list.child(
                panel()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(title(filename(&input.path)))
                            .child(label(detail, color).flex_1().truncate())
                            .child(
                                icon_button(
                                    id(format!("remove-{number}")),
                                    CLOSE,
                                    colors.secondary,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        // Do not keep playing a file that just left the list.
                                        if this.inputs.iter().any(|input| {
                                            input.id == number
                                                && this
                                                    .player
                                                    .as_ref()
                                                    .is_some_and(|p| p.source == input.path)
                                        }) {
                                            this.player = None;
                                        }
                                        this.inputs.retain(|input| input.id != number);
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .when(matches!(input.status, InputStatus::Ready(_)), |item| {
                        item.child(self.file_player(
                            format!("input-{number}"),
                            &input.path,
                            colors.secondary,
                            cx,
                        ))
                    }),
            );
        }
        list
    }

    fn model_rows(&self, cx: &mut Context<Self>) -> Div {
        let colors = theme();
        let model = self.selected_model();
        let installed: Vec<_> = self
            .catalog
            .iter()
            .filter(|model| self.installed.contains(&model.id))
            .collect();
        let can_switch = installed.len() > 1;
        let summary = row("Model")
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(title(
                        model
                            .map_or("No model installed", |model| model.name.as_str())
                            .to_owned(),
                    ))
                    .child(muted(model.map_or_else(
                        || "Install a separation model".into(),
                        |model| model.architecture.clone(),
                    ))),
            )
            .child(
                button(
                    "browse-models",
                    if !can_switch {
                        "Browse models"
                    } else if self.show_model_picker {
                        "Close"
                    } else {
                        "Change"
                    },
                    Tone::Secondary,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if can_switch {
                        this.show_model_picker = !this.show_model_picker;
                    } else {
                        this.page = Page::Models;
                    }
                    cx.notify();
                })),
            );
        let mut rows = div().flex().flex_col().child(summary);
        if !can_switch {
            return rows;
        }
        if self.show_model_picker {
            rows = rows.child(div().flex().flex_col().gap_1().px_2().pb_2().children(
                installed.iter().map(|model| {
                    let chosen = model.id.clone();
                    focusable(div().id(id(format!("pick-{}", model.id))))
                        .flex()
                        .items_center()
                        .justify_between()
                        .flex_wrap()
                        .gap_2()
                        .min_h(px(36.))
                        .px_2()
                        .rounded_lg()
                        .cursor_pointer()
                        .when(self.settings.model.as_ref() == Some(&model.id), |row| {
                            row.bg(rgb(colors.raised))
                        })
                        .hover(|style| style.bg(rgb(theme().hover)))
                        .child(div().text_sm().child(model.name.clone()))
                        .child(muted(model.architecture.clone()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.show_model_picker = false;
                            this.select_model(chosen.clone(), cx);
                        }))
                }),
            ));
        }
        let modes = [
            (ModelMode::Single, "One model"),
            (ModelMode::Ensemble, "Ensemble"),
            (ModelMode::Compare, "Compare"),
        ];
        rows = rows
            .child(divider())
            .child(
                row("Use").child(segments().children(modes.map(|(mode, name)| {
                    segment(name, self.settings.mode == mode)
                        .child(name)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings.mode = mode;
                            this.save_settings(cx);
                        }))
                }))),
            );
        if self.settings.mode == ModelMode::Single {
            return rows;
        }
        let others = installed
            .iter()
            .filter(|model| self.settings.model.as_ref() != Some(&model.id))
            .map(|model| {
                let chosen = model.id.clone();
                let on = self.settings.extra_models.contains(&model.id);
                segment(id(format!("extra-{}", model.id)), on)
                    .child(div().size_2().rounded_full().bg(rgb(if on {
                        colors.text
                    } else {
                        colors.hover
                    })))
                    .child(model.name.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_extra_model(chosen.clone(), cx)
                    }))
            });
        rows.child(row("With").child(div().flex().flex_wrap().gap_2().flex_1().children(others)))
            .child(
                muted(if self.settings.mode == ModelMode::Ensemble {
                    "One result: the average of every chosen model"
                } else {
                    "One result per model, side by side in the mixer"
                })
                .px_4()
                .pb_3(),
            )
    }

    fn stem_row(&self, cx: &mut Context<Self>) -> Div {
        let models = self.chosen_models();
        let mut choices: Vec<(Stems, &str, Vec<&str>)> = vec![
            (Stems::Vocals, "Vocals", vec!["Vocals"]),
            (Stems::Instrumental, "Instrumental", vec!["Instrumental"]),
            (Stems::Both, "Both", vec!["Vocals", "Instrumental"]),
        ];
        let every = all_stems_available(&models);
        if every {
            let stems = models[0].stems();
            let name = if stems.len() == 6 { "All 6" } else { "All 4" };
            choices.push((Stems::All, name, stems.to_vec()));
        }
        // Show what will actually happen if "All" is remembered but unavailable.
        let current = if self.settings.stems == Stems::All && !every {
            Stems::Both
        } else {
            self.settings.stems
        };
        row("Stems").child(
            segments().children(choices.into_iter().map(|(stems, name, colors)| {
                segment(name, current == stems)
                    .children(
                        colors
                            .into_iter()
                            .map(|stem| div().size_2().rounded_full().bg(rgb(stem_color(stem)))),
                    )
                    .child(name)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.settings.stems = stems;
                        this.save_settings(cx);
                    }))
            })),
        )
    }

    pub(super) fn start_bar(&self, cx: &mut Context<Self>) -> Div {
        let has_model = self.selected_model().is_some();
        let count = self
            .inputs
            .iter()
            .filter(|input| matches!(input.status, InputStatus::Ready(_)))
            .count();
        let ready = self.worker_ready && has_model && count > 0;
        let start = if count > 1 {
            format!("Separate {count} files")
        } else {
            "Start separation".into()
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap_3()
            .when(!ready, |row| {
                row.child(muted(if !has_model {
                    "Choose a model to start"
                } else {
                    "Add an audio file to start"
                }))
            })
            .when(ready, |row| {
                row.child(
                    button("preview", "Preview 30 seconds", Tone::Secondary)
                        .h_10()
                        .on_click(cx.listener(|this, _, _, cx| this.preview_excerpt(cx))),
                )
            })
            .child(
                button("start", start, Tone::Primary)
                    .h_10()
                    .px_5()
                    .when(ready, |start| {
                        start.on_click(cx.listener(|this, _, _, cx| this.queue_inputs(cx)))
                    })
                    .when(!ready, |start| start.opacity(0.35).cursor_default()),
            )
    }

    pub(super) fn separate_page(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_4()
            // The newest job goes first so its stems are never below the fold.
            .when_some(self.featured(), |page, job| {
                page.child(self.job_card(job, cx))
            })
            .child(self.dropzone(cx))
            .when(!self.inputs.is_empty(), |page| {
                page.child(self.input_list(cx))
            })
            .child(
                panel()
                    .flex()
                    .flex_col()
                    .child(self.model_rows(cx))
                    .child(divider())
                    .child(self.stem_row(cx))
                    .child(divider())
                    .child(self.output_rows(cx)),
            )
    }
}
