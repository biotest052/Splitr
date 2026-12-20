use gpui::{Context, Div, FontWeight, div, prelude::*, px};
use splitr_core::models::Model;

use super::id;
use crate::app::{Desktop, Page};
use crate::widgets::*;

impl Desktop {
    fn model_entry(&self, model: &Model, cx: &mut Context<Self>) -> Div {
        let colors = theme();
        let installed = self.installed.contains(&model.id);
        let selected = self.settings.model.as_ref() == Some(&model.id);
        let installing = self
            .installing
            .as_ref()
            .filter(|installing| installing.id == model.id);

        let mut details = vec![model.architecture.clone(), model.creator.clone()];
        if installed {
            details.push(format!("{} on disk", bytes(model.disk_size())));
        } else if model.expected_size().is_some() {
            details.push(model.download_size.clone());
        }
        if model.is_demucs() {
            details.push(format!("{} stems", model.stems().len()));
        }
        let scores = [
            ("Vocal SDR", &model.vocals_sdr),
            ("Instrumental SDR", &model.instrumental_sdr),
        ]
        .into_iter()
        .filter_map(|(name, score)| {
            score.as_ref().map(|score| {
                format!(
                    "{name} {} dB · {} · {}",
                    score.db, score.dataset, score.method
                )
            })
        });
        let (speed, memory) = self.measured(&model.id, self.settings.preset);
        let measured = speed.map(|speed| {
            let memory = memory.map_or_else(String::new, |m| format!(" · {} of RAM", bytes(m)));
            format!("On this computer: {speed:.1}× real time{memory}")
        });
        let text = div()
            .flex()
            .flex_col()
            .min_w(px(220.))
            .flex_1()
            .child(title(model.name.clone()))
            .child(muted(details.join(" · ")))
            .children(scores.map(muted))
            .children(measured.map(|line| label(line, colors.secondary)))
            .child(muted(model.license.clone()));

        let source = model.source.clone();
        let button_id = |name: &str| id(format!("{name}-{}", model.id));
        let mut actions = div()
            .flex()
            .items_center()
            .justify_end()
            .flex_wrap()
            .gap_2()
            .child(
                button(button_id("source"), "Source", Tone::Quiet)
                    .on_click(move |_, _, cx| cx.open_url(&source)),
            );
        if installed {
            let doomed = model.clone();
            actions = actions.child(button(button_id("delete"), "Delete", Tone::Quiet).on_click(
                cx.listener(move |this, _, window, cx| {
                    this.delete_model(doomed.clone(), window, cx)
                }),
            ));
        }
        if installing.is_some() {
            if self.download_abort.is_some() {
                actions = actions.child(
                    button("cancel-download", "Cancel", Tone::Secondary).on_click(cx.listener(
                        |this, _, _, cx| {
                            if let Some(download) = this.download_abort.take() {
                                download.abort();
                                cx.notify();
                            }
                        },
                    )),
                );
            }
        } else if selected && installed {
            actions = actions.child(label("In use", colors.text).px_3());
        } else if installed {
            let chosen = model.id.clone();
            actions = actions.child(
                button(button_id("select"), "Use", Tone::Secondary).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.page = Page::Separate;
                        this.select_model(chosen.clone(), cx);
                    },
                )),
            );
        } else if self.installing.is_none() && self.setup_stage.is_none() {
            if !model.is_worker_model() {
                let import = model.clone();
                actions = actions.child(
                    button(button_id("import"), "Import ONNX", Tone::Quiet).on_click(
                        cx.listener(move |this, _, _, cx| this.import_model(import.clone(), cx)),
                    ),
                );
            }
            let download = model.clone();
            actions = actions.child(
                button(button_id("download"), "Download", Tone::Secondary).on_click(
                    cx.listener(move |this, _, _, cx| this.install(download.clone(), None, cx)),
                ),
            );
        }

        let mut entry = div().flex().flex_col().gap_2().p_4().child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(text)
                .child(actions),
        );
        if let Some(installing) = installing {
            let total = model.expected_size().filter(|_| !installing.verifying);
            let status = match total {
                _ if installing.verifying => "Verifying…".into(),
                Some(total) => format!(
                    "Downloading · {} of {} · {}%",
                    bytes(installing.bytes),
                    bytes(total),
                    (installing.bytes * 100 / total.max(1)).min(100)
                ),
                None => format!("Downloading · {} received", bytes(installing.bytes)),
            };
            let bar = match total {
                Some(total) => {
                    progress_bar(installing.bytes as f32 / total.max(1) as f32, colors.text)
                }
                None => activity_bar(button_id("installing"), colors.text),
            };
            entry = entry.child(bar).child(muted(status));
        }
        entry
    }

    pub(super) fn models_page(&self, cx: &mut Context<Self>) -> Div {
        let installed = self
            .catalog
            .iter()
            .filter(|model| self.installed.contains(&model.id));
        let used: u64 = installed.clone().map(Model::disk_size).sum();
        let mut page = div().flex().flex_col().gap_3().child(muted(format!(
            "{} installed · {} on disk",
            installed.count(),
            bytes(used)
        )));
        for (purpose, heading) in [
            ("vocals", "Made for vocals"),
            ("instrumental", "Made for instrumentals"),
            ("multi", "Several instruments"),
        ] {
            // Fastest measured first, so the choice within a group is easy.
            let mut group: Vec<&Model> = self
                .catalog
                .iter()
                .filter(|model| model.purpose == purpose)
                .collect();
            let speed = |m: &Model| self.measured(&m.id, self.settings.preset).0.unwrap_or(0.);
            group.sort_by(|a, b| speed(b).total_cmp(&speed(a)));
            let mut list = panel().flex().flex_col();
            for (index, model) in group.into_iter().enumerate() {
                if index > 0 {
                    list = list.child(divider());
                }
                list = list.child(self.model_entry(model, cx));
            }
            page = page
                .child(
                    div()
                        .pt_2()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(heading),
                )
                .child(list);
        }
        page
    }
}
