use std::time::{Duration, Instant};

use gpui::{Context, Div, ExternalPaths, Stateful, deferred, div, prelude::*, px, rgb, rgba};
use splitr_core::{
    ensemble::{Algorithm, Ensemble},
    models::Model,
    settings::{Format, ModelMode, Preset, Stems, Tuning},
};

use super::id;
use crate::app::{Desktop, InputStatus, Page, all_stems_available, filename};
use crate::widgets::*;

type Pick = Box<dyn Fn(&mut Desktop, &mut Context<Desktop>)>;

/// One line of a dropdown.
struct Choice {
    text: String,
    on: bool,
    pick: Pick,
}

fn choice(
    text: impl Into<String>,
    on: bool,
    pick: impl Fn(&mut Desktop, &mut Context<Desktop>) + 'static,
) -> Choice {
    Choice {
        text: text.into(),
        on,
        pick: Box::new(pick),
    }
}

fn method(model: &Model) -> &'static str {
    if model.is_demucs() {
        "Demucs"
    } else if model.filename.ends_with(".onnx") {
        "MDX-Net"
    } else {
        "RoFormer"
    }
}

/// Picks a tuning value.
fn tuned<T: Copy + 'static>(
    text: String,
    on: bool,
    value: T,
    set: fn(&mut Tuning, Option<T>),
) -> Choice {
    choice(text, on, move |this, cx| {
        set(&mut this.settings.tuning, Some(value));
        this.save_settings(cx);
    })
}

/// Leaves a value to the model's recommendation, or the quality preset.
fn auto<T: 'static>(on: bool, set: fn(&mut Tuning, Option<T>)) -> Choice {
    choice("Auto", on, move |this, cx| {
        set(&mut this.settings.tuning, None);
        this.save_settings(cx);
    })
}

impl Desktop {
    /// A labelled list that opens under its button.
    fn dropdown(
        &self,
        key: &'static str,
        caption: String,
        current: String,
        choices: Vec<Choice>,
        cx: &mut Context<Self>,
    ) -> Div {
        let colors = theme();
        let open = self.open_menu == Some(key);
        let trigger = focusable(div().id(key))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .h(px(36.))
            .px_3()
            .rounded_lg()
            .cursor_pointer()
            .bg(rgb(colors.raised))
            .hover(|style| style.bg(rgb(theme().hover)))
            .child(div().text_sm().truncate().child(current))
            .child(icon(CHEVRON, colors.muted, 1.))
            .on_click(cx.listener(move |this, _, _, cx| {
                // The click that closed the menu also lands here; leave it closed.
                if this
                    .menu_dismissed
                    .is_some_and(|(k, at)| k == key && at.elapsed() < Duration::from_millis(250))
                {
                    return;
                }
                this.open_menu = (this.open_menu != Some(key)).then_some(key);
                cx.notify();
            }));
        let menu = div()
            .id(id(format!("{key}-menu")))
            .occlude()
            .min_w(px(160.))
            .max_h(px(260.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p_1()
            .rounded_lg()
            .border_1()
            .border_color(rgb(colors.hover))
            .bg(rgb(colors.raised))
            .shadow_md()
            .on_mouse_down_out(cx.listener(move |this, _, _, cx| {
                if this.open_menu == Some(key) {
                    this.open_menu = None;
                    this.menu_dismissed = Some((key, Instant::now()));
                    cx.notify();
                }
            }))
            .children(choices.into_iter().enumerate().map(|(index, line)| {
                let pick = line.pick;
                div()
                    .id(id(format!("{key}-{index}")))
                    .flex()
                    .items_center()
                    .h(px(28.))
                    .px_2()
                    .rounded_md()
                    .text_sm()
                    .cursor_pointer()
                    .when(line.on, |item| item.bg(rgb(colors.hover)))
                    .hover(|style| style.bg(rgb(theme().hover)))
                    .child(line.text)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        pick(this, cx);
                        this.open_menu = None;
                        cx.notify();
                    }))
            }));
        div()
            .relative()
            .flex()
            .flex_col()
            .gap_1()
            .flex_1()
            .min_w(px(180.))
            .child(label(caption, colors.secondary))
            .child(trigger)
            .when(open, |column| {
                column.child(
                    deferred(div().absolute().top(px(64.)).left_0().child(menu)).with_priority(1),
                )
            })
    }

    /// Input and output, one line each: button, what is chosen, folder.
    fn source_rows(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let colors = theme();
        let field = |text: String, filled: bool| {
            div()
                .flex_1()
                .min_w_0()
                .h(px(36.))
                .px_3()
                .flex()
                .items_center()
                .rounded_lg()
                .border_1()
                .border_color(rgba(theme().hairline))
                .bg(rgb(colors.background))
                .text_sm()
                .text_color(rgb(if filled { colors.text } else { colors.muted }))
                .child(div().truncate().child(text))
        };
        let wide = |id: &'static str, text: &'static str| {
            button(id, text, Tone::Secondary).h(px(36.)).w(px(128.))
        };
        let ready = self
            .inputs
            .iter()
            .filter(|input| matches!(input.status, InputStatus::Ready(_)))
            .count();
        let chosen = match (self.inputs.len(), self.inputs.first()) {
            (0, _) => "Drop audio files or a folder here".to_owned(),
            (1, Some(input)) => filename(&input.path),
            (count, _) if ready == count => format!("{count} files"),
            (count, _) => format!("{count} files, {ready} ready"),
        };
        let folder = self.settings.output.as_ref().map_or_else(
            || "Next to the original".to_owned(),
            |path| path.display().to_string(),
        );
        div()
            .id("audio-drop")
            .flex()
            .flex_col()
            .gap_2()
            .rounded_xl()
            .drag_over::<ExternalPaths>(|style, _, _, _| style.bg(rgb(theme().raised)))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        wide("browse-audio", "Select input")
                            .on_click(cx.listener(|this, _, _, cx| this.browse_audio(false, cx))),
                    )
                    .child(field(chosen, !self.inputs.is_empty()))
                    .child(
                        icon_button("browse-folder", FOLDER, colors.secondary)
                            .h(px(36.))
                            .on_click(cx.listener(|this, _, _, cx| this.browse_audio(true, cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        wide("output-folder", "Select output")
                            .on_click(cx.listener(|this, _, _, cx| this.choose_output(cx))),
                    )
                    .child(field(folder, self.settings.output.is_some()))
                    .child(
                        icon_button("output-folder-icon", FOLDER, colors.secondary)
                            .h(px(36.))
                            .on_click(cx.listener(|this, _, _, cx| this.choose_output(cx))),
                    ),
            )
    }

    /// Format, method, tuning, model and the common switches.
    fn controls(&self, cx: &mut Context<Self>) -> Div {
        let colors = theme();
        let tuning = &self.settings.tuning;
        let installed: Vec<&Model> = self
            .catalog
            .iter()
            .filter(|model| self.installed.contains(&model.id))
            .collect();
        let current = self.selected_model();
        let kind = current.map_or("MDX-Net", method);

        let radios = div()
            .flex()
            .justify_end()
            .gap_3()
            .child(
                radio(
                    "format-wav",
                    "WAV",
                    matches!(
                        self.settings.format,
                        Format::Wav | Format::Wav24 | Format::WavFloat
                    ),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if !matches!(
                        this.settings.format,
                        Format::Wav | Format::Wav24 | Format::WavFloat
                    ) {
                        this.settings.format = Format::Wav;
                        this.save_settings(cx);
                    }
                })),
            )
            .child(
                radio("format-flac", "FLAC", self.settings.format == Format::Flac).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.settings.format = Format::Flac;
                        this.save_settings(cx);
                    }),
                ),
            )
            .child(
                radio("format-mp3", "MP3", self.settings.format == Format::Mp3).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.settings.format = Format::Mp3;
                        this.save_settings(cx);
                    }),
                ),
            );

        let mut methods = Vec::new();
        for name in ["MDX-Net", "RoFormer", "Demucs"] {
            if let Some(first) = installed.iter().find(|model| method(model) == name) {
                let id = first.id.clone();
                methods.push(choice(name, name == kind, move |this, cx| {
                    if this.selected_model().map(method) != Some(name) {
                        this.select_model(id.clone(), cx);
                    }
                }));
            }
        }
        let method_text = if installed.is_empty() {
            "None installed".to_owned()
        } else {
            kind.to_owned()
        };

        let model_tuning = current.and_then(|m| m.recommended.as_ref());
        // What the dropdown shows: your pick, or Auto and what Auto means here.
        let shown = |mine: Option<String>, auto: Option<String>| match (mine, auto) {
            (Some(text), _) => text,
            (None, Some(text)) => format!("Auto · {text}"),
            (None, None) => "Auto".to_owned(),
        };
        let (tune_name, tune_text, tune_choices) = if kind == "Demucs" {
            let mut choices = vec![auto(tuning.shifts.is_none(), |t, v| t.shifts = v)];
            for n in Tuning::SHIFT_RANGE.0..=Tuning::SHIFT_RANGE.1 {
                choices.push(tuned(n.to_string(), tuning.shifts == Some(n), n, |t, v| {
                    t.shifts = v
                }));
            }
            (
                "Shifts",
                shown(
                    tuning.shifts.map(|v| v.to_string()),
                    model_tuning.and_then(|m| m.shifts).map(|v| v.to_string()),
                ),
                choices,
            )
        } else {
            let mut choices = vec![auto(tuning.segment_size.is_none(), |t, v| {
                t.segment_size = v
            })];
            for n in Tuning::SEGMENT_SIZES {
                choices.push(tuned(
                    n.to_string(),
                    tuning.segment_size == Some(n),
                    n,
                    |t, v| t.segment_size = v,
                ));
            }
            (
                "Segment size",
                shown(
                    tuning.segment_size.map(|v| v.to_string()),
                    model_tuning
                        .and_then(|m| m.segment_size)
                        .map(|v| v.to_string()),
                ),
                choices,
            )
        };
        let (overlap_text, overlap_choices) = if kind == "RoFormer" {
            let mut choices = vec![auto(tuning.overlap_windows.is_none(), |t, v| {
                t.overlap_windows = v
            })];
            for n in [2u32, 4, 6, 8, 12, 16, 24, 32, 50] {
                choices.push(tuned(
                    n.to_string(),
                    tuning.overlap_windows == Some(n),
                    n,
                    |t, v| t.overlap_windows = v,
                ));
            }
            (
                shown(
                    tuning.overlap_windows.map(|v| v.to_string()),
                    model_tuning
                        .and_then(|m| m.overlap_windows)
                        .map(|v| v.to_string()),
                ),
                choices,
            )
        } else {
            let percent = |v: f32| format!("{:.0}%", v * 100.);
            let mut choices = vec![auto(tuning.overlap.is_none(), |t, v| t.overlap = v)];
            for step in 1..=19u32 {
                let value = step as f32 / 20.;
                choices.push(tuned(
                    format!("{}%", step * 5),
                    tuning.overlap.is_some_and(|v| (v - value).abs() < 0.001),
                    value,
                    |t, v| t.overlap = v,
                ));
            }
            (
                shown(
                    tuning.overlap.map(percent),
                    model_tuning.and_then(|m| m.overlap).map(percent),
                ),
                choices,
            )
        };

        let models: Vec<Choice> = installed
            .iter()
            .filter(|model| method(model) == kind)
            .map(|model| {
                let chosen = model.id.clone();
                choice(
                    model.name.clone(),
                    current.is_some_and(|c| c.id == model.id),
                    move |this, cx| this.select_model(chosen.clone(), cx),
                )
            })
            .collect();
        let model_text = current.map_or("No model installed".to_owned(), |m| m.name.clone());

        let switches = div()
            .flex()
            .flex_col()
            .min_w(px(180.))
            .child(
                checkbox(
                    "only-vocals",
                    "Vocals only",
                    self.settings.stems == Stems::Vocals,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.settings.stems = if this.settings.stems == Stems::Vocals {
                        Stems::Both
                    } else {
                        Stems::Vocals
                    };
                    this.save_settings(cx);
                })),
            )
            .child(
                checkbox(
                    "only-instrumental",
                    "Instrumental only",
                    self.settings.stems == Stems::Instrumental,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.settings.stems = if this.settings.stems == Stems::Instrumental {
                        Stems::Both
                    } else {
                        Stems::Instrumental
                    };
                    this.save_settings(cx);
                })),
            )
            .child(
                checkbox(
                    "ensemble-mode",
                    "Ensemble mode",
                    self.settings.mode == ModelMode::Ensemble,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.settings.mode = if this.settings.mode == ModelMode::Ensemble {
                        ModelMode::Single
                    } else {
                        ModelMode::Ensemble
                    };
                    this.save_settings(cx);
                })),
            )
            .child(
                checkbox("sample-mode", "Sample mode (30s)", self.sample_mode).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.sample_mode = !this.sample_mode;
                        cx.notify();
                    }),
                ),
            );

        let mut panel = panel().flex().flex_col().gap_4().p_4().child(radios).child(
            div()
                .flex()
                .flex_wrap()
                .gap_3()
                .child(self.dropdown(
                    "menu-method",
                    "Process method".into(),
                    method_text,
                    methods,
                    cx,
                ))
                .child(self.dropdown("menu-tune", tune_name.into(), tune_text, tune_choices, cx))
                .child(
                    self.dropdown(
                        "menu-overlap",
                        if kind == "RoFormer" {
                            "Overlap windows"
                        } else {
                            "Overlap"
                        }
                        .into(),
                        overlap_text,
                        overlap_choices,
                        cx,
                    ),
                ),
        );
        panel = panel.child(
            div()
                .flex()
                .flex_wrap()
                .items_end()
                .gap_3()
                .child(self.dropdown(
                    "menu-model",
                    format!("Choose {kind} model"),
                    model_text,
                    models,
                    cx,
                ))
                .child(switches),
        );
        if installed.is_empty() {
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(muted("Models are installed from Settings"))
                    .child(
                        button("open-settings", "Open Settings", Tone::Secondary).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.page = Page::Settings;
                                cx.notify();
                            }),
                        ),
                    ),
            );
        }
        let _ = colors;
        panel
    }

    /// Which models take part, how much each counts, and how they are merged.
    fn ensemble_panel(&self, cx: &mut Context<Self>) -> Div {
        let colors = theme();
        let ensemble = &self.settings.ensemble;
        let average = ensemble.algorithm.is_average();
        let entity = cx.entity();
        let weight_handler = |id: &str, delta: i32| -> Option<Handler> {
            let now = ensemble.weight(id) as i32;
            let (low, high) = Ensemble::WEIGHT_RANGE;
            let next = now + delta;
            (next >= low as i32 && next <= high as i32).then(|| {
                let (entity, id) = (entity.clone(), id.to_owned());
                Box::new(move |_: &mut gpui::Window, cx: &mut gpui::App| {
                    entity.update(cx, |this, cx| {
                        this.settings
                            .ensemble
                            .weights
                            .insert(id.clone(), next as u32);
                        this.save_settings(cx);
                    })
                }) as Handler
            })
        };
        let mut list = div().flex().flex_col().gap_1();
        for model in self
            .catalog
            .iter()
            .filter(|m| self.installed.contains(&m.id))
        {
            let main = self.settings.model.as_ref() == Some(&model.id);
            let on = main || self.settings.extra_models.contains(&model.id);
            let chosen = model.id.clone();
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        checkbox(id(format!("ensemble-{}", model.id)), model.name.clone(), on)
                            .flex_1()
                            .min_w_0()
                            .when(!main, |item| {
                                item.on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_extra_model(chosen.clone(), cx)
                                }))
                            }),
                    )
                    .child(muted(if main { "Main model" } else { method(model) }))
                    .when(on && average, |line| {
                        line.child(stepper(
                            format!("weight-{}", model.id),
                            format!("×{}", ensemble.weight(&model.id)),
                            weight_handler(&model.id, -1),
                            weight_handler(&model.id, 1),
                        ))
                    }),
            );
        }
        let choices = Algorithm::ALL
            .into_iter()
            .map(|algorithm| {
                choice(
                    algorithm.label(),
                    ensemble.algorithm == algorithm,
                    move |this, cx| {
                        this.settings.ensemble.algorithm = algorithm;
                        this.save_settings(cx);
                    },
                )
            })
            .collect();
        let count = self.chosen_models().len();
        panel()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap_3()
                    .child(self.dropdown(
                        "menu-algorithm",
                        "Ensemble algorithm".into(),
                        ensemble.algorithm.label().into(),
                        choices,
                        cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(220.))
                            .pb_2()
                            .child(muted(ensemble.algorithm.hint())),
                    ),
            )
            .child(list)
            .when(count < 2, |panel| {
                panel.child(label("Tick at least one more model", colors.secondary))
            })
    }

    /// Ensembles, which stems, quality and the finer tuning.
    fn more_options(&self, cx: &mut Context<Self>) -> Div {
        let tuning = self
            .settings
            .tuning
            .resolved(self.selected_model().and_then(|m| m.recommended.as_ref()));
        let models = self.chosen_models();
        let mdx = models.iter().any(|m| method(m) == "MDX-Net");
        let transformer = models.iter().any(|m| method(m) == "RoFormer");
        let presets = [
            (Preset::Fast, "Fast"),
            (Preset::Balanced, "Balanced"),
            (Preset::Best, "Best"),
        ];
        let mut rows = div()
            .flex()
            .flex_col()
            .child(
                row("Quality").child(segments().children(presets.map(|(preset, name)| {
                    segment(name, self.settings.preset == preset)
                        .child(name)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings.preset = preset;
                            this.save_settings(cx);
                        }))
                }))),
            )
            .child(divider())
            .child(self.stem_row(cx));
        if self.installed.len() > 1 {
            rows = rows.child(divider()).child(
                row("Compare").child(
                    checkbox(
                        "compare-mode",
                        "One result per model, side by side in the mixer",
                        self.settings.mode == ModelMode::Compare,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings.mode = if this.settings.mode == ModelMode::Compare {
                            ModelMode::Single
                        } else {
                            ModelMode::Compare
                        };
                        this.save_settings(cx);
                    })),
                ),
            );
        }
        if mdx || transformer {
            let (low, high) = Tuning::BATCH_RANGE;
            let (less, more) = self.nudge(
                (low..=high).collect(),
                tuning.batch_size.unwrap_or(1),
                |t, v| t.batch_size = Some(v),
                cx,
            );
            rows = rows.child(divider()).child(
                row("Batch")
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(muted("Faster with more memory")),
                    )
                    .child(stepper(
                        "batch",
                        tuning.batch_size.unwrap_or(1).to_string(),
                        less,
                        more,
                    )),
            );
        }
        if mdx {
            rows = rows.child(divider()).child(
                row("Denoise")
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(muted("Extra pass for MDX-Net")),
                    )
                    .child(segments().children([(false, "Off"), (true, "On")].map(
                        |(on, text)| {
                            segment(
                                format!("denoise-{text}"),
                                tuning.denoise.unwrap_or(false) == on,
                            )
                            .child(text)
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.settings.tuning.denoise = Some(on);
                                    this.save_settings(cx);
                                },
                            ))
                        },
                    ))),
            );
        }
        panel().child(rows)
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

    /// Steps a setting through `values` (sorted); `None` at either end.
    fn nudge<T: Copy + PartialOrd + 'static>(
        &self,
        values: Vec<T>,
        current: T,
        set: fn(&mut Tuning, T),
        cx: &mut Context<Self>,
    ) -> (Option<Handler>, Option<Handler>) {
        let below = values.iter().copied().rev().find(|&v| v < current);
        let above = values.iter().copied().find(|&v| v > current);
        let entity = cx.entity();
        let action = |target: Option<T>| {
            target.map(|value| {
                let entity = entity.clone();
                Box::new(move |_: &mut gpui::Window, cx: &mut gpui::App| {
                    entity.update(cx, |this, cx| {
                        set(&mut this.settings.tuning, value);
                        this.save_settings(cx);
                    })
                }) as Handler
            })
        };
        (action(below), action(above))
    }

    /// Starts the queue, or a 30 second sample of the first file.
    pub(super) fn start(&mut self, cx: &mut Context<Self>) {
        if self.sample_mode {
            self.preview_excerpt(cx);
        } else {
            self.queue_inputs(cx);
        }
    }

    pub(super) fn start_bar(&self, cx: &mut Context<Self>) -> Div {
        let has_model = self.selected_model().is_some();
        let count = self
            .inputs
            .iter()
            .filter(|input| matches!(input.status, InputStatus::Ready(_)))
            .count();
        let ready = self.worker_ready && has_model && count > 0;
        let start = if self.sample_mode {
            "Process 30 second sample".to_owned()
        } else if count > 1 {
            format!("Process {count} files")
        } else {
            "Start processing".to_owned()
        };
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                icon_button("more-options", SLIDERS, theme().secondary)
                    .h_10()
                    .w_10()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_more = !this.show_more;
                        cx.notify();
                    })),
            )
            .when(!ready, |row| {
                row.child(muted(if !has_model {
                    "Install a model in Settings"
                } else {
                    "Add an audio file to start"
                }))
            })
            .child(div().flex_1())
            .child(
                button("start", start, Tone::Primary)
                    .h_10()
                    .px_6()
                    .when(ready, |start| {
                        start.on_click(cx.listener(|this, _, _, cx| this.start(cx)))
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
            .child(self.source_rows(cx))
            .when(!self.inputs.is_empty(), |page| {
                page.child(self.input_list(cx))
            })
            .child(self.controls(cx))
            .when(self.settings.mode == ModelMode::Ensemble, |page| {
                page.child(self.ensemble_panel(cx))
            })
            .when(self.show_more, |page| page.child(self.more_options(cx)))
    }
}
