use gpui::{
    Animation, AnimationExt, Context, Div, ExternalPaths, Stateful, Window, div, prelude::*, px,
    rgb,
};
use splitr_core::separation::Stage;
use splitr_core::settings::{Format, Stems};
use splitr_core::worker::SetupStage;
use std::time::Duration;

use crate::app::{Desktop, InputStatus, Job, JobFilter, JobStatus, Page, filename};

const BACKGROUND: u32 = 0x141416;
const SIDEBAR: u32 = 0x101012;
const PANEL: u32 = 0x1a1a1d;
const BORDER: u32 = 0x2d2d32;
const TEXT: u32 = 0xeeedf0;
const SECONDARY: u32 = 0xb7b5bd;
const MUTED: u32 = 0x92909b;
const ACCENT: u32 = 0xc3b4eb;
const SELECTED: u32 = 0x26262b;

fn section(title: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(div().text_sm().text_color(rgb(SECONDARY)).child(title))
}

fn card() -> Div {
    div()
        .min_w_0()
        .rounded_lg()
        .border_1()
        .border_color(rgb(BORDER))
        .bg(rgb(PANEL))
        .p_4()
}

fn muted(text: impl Into<gpui::SharedString>) -> Div {
    div()
        .min_w_0()
        .text_sm()
        .text_color(rgb(MUTED))
        .child(text.into())
}

#[derive(Clone, Copy)]
enum Tone {
    Primary,
    Secondary,
    Selected,
}

fn control(id: impl Into<gpui::ElementId>, tone: Tone) -> Stateful<Div> {
    let (background, border, ink, hover) = match tone {
        Tone::Primary => (TEXT, TEXT, BACKGROUND, 0xd7d5dd),
        Tone::Secondary => (SELECTED, BORDER, TEXT, 0x313137),
        Tone::Selected => (SELECTED, 0x666073, ACCENT, 0x313137),
    };
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h_8()
        .gap_2()
        .rounded_md()
        .border_1()
        .border_color(rgb(border))
        .px_3()
        .cursor_pointer()
        .text_sm()
        .bg(rgb(background))
        .text_color(rgb(ink))
        .hover(move |style| style.bg(rgb(hover)))
        .active(move |style| style.border_color(rgb(ink)))
}

fn button(id: impl Into<gpui::ElementId>, text: &'static str, primary: bool) -> Stateful<Div> {
    control(
        id,
        if primary {
            Tone::Primary
        } else {
            Tone::Secondary
        },
    )
    .child(text)
}

fn choice(id: &'static str, text: &'static str, selected: bool) -> Stateful<Div> {
    control(
        id,
        if selected {
            Tone::Selected
        } else {
            Tone::Secondary
        },
    )
    .child(text)
}

fn line_icon(lines: &'static [&'static [(f32, f32)]], color: u32) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let at = |(x, y)| bounds.origin + gpui::point(px(x), px(y));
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
    .size_4()
    .flex_shrink_0()
}

impl Desktop {
    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let compact = self.settings.compact_sidebar;
        let mut sidebar = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .h_full()
            .w(px(if compact { 64. } else { 216. }))
            .bg(rgb(SIDEBAR))
            .border_r_1()
            .border_color(rgb(BORDER))
            .px_3()
            .py_4()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .h_10()
                    .px_2()
                    .mb_4()
                    .text_lg()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(line_icon(
                        &[
                            &[(1., 8.), (5., 8.), (10., 3.), (15., 3.)],
                            &[(5., 8.), (10., 13.), (15., 13.)],
                        ],
                        ACCENT,
                    ))
                    .when(!compact, |brand| brand.child("SPLITR")),
            );
        const DESTINATIONS: [(Page, &str, &[&[(f32, f32)]]); 4] = [
            (
                Page::Separate,
                "Separate",
                &[
                    &[(1., 8.), (5., 8.), (10., 3.), (15., 3.)],
                    &[(5., 8.), (10., 13.), (15., 13.)],
                ],
            ),
            (
                Page::Models,
                "Models",
                &[
                    &[(8., 2.), (14., 5.), (8., 8.), (2., 5.), (8., 2.)],
                    &[(2., 8.), (8., 11.), (14., 8.)],
                    &[(2., 11.), (8., 14.), (14., 11.)],
                ],
            ),
            (
                Page::Jobs,
                "Jobs",
                &[
                    &[(2., 3.), (14., 3.), (14., 13.), (2., 13.), (2., 3.)],
                    &[(5., 6.), (11., 6.)],
                    &[(5., 10.), (11., 10.)],
                ],
            ),
            (
                Page::Settings,
                "Settings",
                &[
                    &[(2., 4.), (5., 4.)],
                    &[(8., 4.), (14., 4.)],
                    &[(5., 2.), (5., 6.)],
                    &[(2., 12.), (9., 12.)],
                    &[(12., 12.), (14., 12.)],
                    &[(9., 10.), (9., 14.)],
                ],
            ),
        ];
        for (page, name, icon) in DESTINATIONS {
            let selected = self.page == page;
            sidebar = sidebar.child(
                div()
                    .id(name)
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_2()
                    .h_9()
                    .cursor_pointer()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if selected { BORDER } else { SIDEBAR }))
                    .text_sm()
                    .bg(rgb(if selected { SELECTED } else { SIDEBAR }))
                    .text_color(rgb(if selected { TEXT } else { SECONDARY }))
                    .hover(|style| style.bg(rgb(SELECTED)))
                    .child(line_icon(icon, if selected { ACCENT } else { MUTED }))
                    .when(!compact, |row| row.child(name))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.page = page;
                        cx.notify();
                    })),
            );
        }
        sidebar.child(div().flex_1()).child(
            control("sidebar-width", Tone::Secondary)
                .px_0()
                .child(line_icon(
                    if compact {
                        &[&[(6., 4.), (10., 8.), (6., 12.)]]
                    } else {
                        &[&[(10., 4.), (6., 8.), (10., 12.)]]
                    },
                    SECONDARY,
                ))
                .when(!compact, |row| row.child("Collapse sidebar"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.settings.compact_sidebar = !this.settings.compact_sidebar;
                    this.save_settings(cx);
                })),
        )
    }

    fn separate_page(&self, cx: &mut Context<Self>) -> Div {
        let dropzone = div()
            .id("audio-drop")
            .min_w_0()
            .rounded_lg()
            .border_1()
            .border_dashed()
            .border_color(rgb(0x55515f))
            .bg(rgb(PANEL))
            .p_5()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_4()
            .on_drop(cx.listener(|this, files: &ExternalPaths, _, cx| {
                this.add_paths(files.paths().to_vec(), cx)
            }))
            .child(
                div()
                    .text_base()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child("Drop audio here"),
            )
            .child(
                button("browse-audio", "Browse files", false)
                    .on_click(cx.listener(|this, _, _, cx| this.browse_audio(cx))),
            );

        let mut inputs = section("Input files");
        for input in &self.inputs {
            let id = input.id;
            let path = input.path.clone();
            let detail = match &input.status {
                InputStatus::Ready(info) => {
                    let duration = info
                        .duration
                        .as_deref()
                        .and_then(|value| value.parse::<f64>().ok())
                        .map(|seconds| {
                            format!("{:02}:{:02}", seconds as u64 / 60, seconds as u64 % 60)
                        })
                        .unwrap_or_else(|| "—".into());
                    let layout = match info.channels {
                        1 => "Mono".into(),
                        2 => "Stereo".into(),
                        channels => format!("{channels} channels"),
                    };
                    format!("{duration}  ·  {} Hz  ·  {layout}", info.sample_rate)
                }
                InputStatus::Inspecting => "Reading audio…".into(),
                InputStatus::Invalid(error) => error.clone(),
            };
            inputs = inputs.child(
                card()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .flex_wrap()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(filename(&input.path))
                            .child(muted(detail)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .when(matches!(input.status, InputStatus::Ready(_)), |row| {
                                row.child(button(("preview-input", id), "Play", false).on_click(
                                    cx.listener(move |this, _, _, cx| this.preview(&path, cx)),
                                ))
                            })
                            .child(button(("remove-input", id), "Remove", false).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.inputs.retain(|input| input.id != id);
                                    cx.notify();
                                }),
                            )),
                    ),
            );
        }

        let model = self
            .catalog
            .iter()
            .find(|model| self.selected.as_ref() == Some(&model.id));
        let installed_models = self
            .catalog
            .iter()
            .filter(|model| self.installed.contains(&model.id));
        let can_switch = installed_models.clone().count() > 1;
        let model_card = card()
            .flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        model
                            .map_or("No model installed", |model| model.name.as_str())
                            .to_owned(),
                    )
                    .child(muted(
                        model.map_or("Install a separation model".into(), |model| {
                            model.architecture.clone()
                        }),
                    )),
            )
            .child(
                button(
                    "browse-models",
                    if can_switch {
                        "Change model"
                    } else {
                        "Browse models"
                    },
                    false,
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

        let ready = self.worker_ready
            && model.is_some()
            && self
                .inputs
                .iter()
                .any(|input| matches!(input.status, InputStatus::Ready(_)));
        let actions = div()
            .flex()
            .gap_3()
            .items_center()
            .flex_wrap()
            .when(ready, |row| {
                row.child(
                    button("start", "Start separation", true)
                        .on_click(cx.listener(|this, _, _, cx| this.queue_inputs(cx))),
                )
            })
            .when(!ready, |row| row.child(muted("Add an audio file to start")))
            .when(self.playback.is_some(), |row| {
                row.child(
                    button("stop-input", "Stop playback", false).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.playback = None;
                            cx.notify();
                        },
                    )),
                )
            })
            .when(
                !self.jobs.is_empty() && self.featured_job.is_none(),
                |row| {
                    row.child(
                        button("view-jobs", "View jobs", false).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.page = Page::Jobs;
                                cx.notify();
                            },
                        )),
                    )
                },
            );

        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(dropzone)
            .when(!self.inputs.is_empty(), |page| page.child(inputs))
            .child(section("Model").child(model_card).when(
                can_switch && self.show_model_picker,
                |section| {
                    section.child(
                        card()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(installed_models.map(|model| {
                                let id = model.id.clone();
                                control(
                                    format!("pick-{id}"),
                                    if self.selected.as_ref() == Some(&id) {
                                        Tone::Selected
                                    } else {
                                        Tone::Secondary
                                    },
                                )
                                .w_full()
                                .justify_between()
                                .gap_2()
                                .flex_wrap()
                                .child(model.name.clone())
                                .child(muted(model.architecture.clone()))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.selected = Some(id.clone());
                                        this.show_model_picker = false;
                                        cx.notify();
                                    },
                                ))
                            })),
                    )
                },
            ))
            .child(
                section("Stems").child(
                    div().flex().flex_wrap().gap_2().children(
                        [
                            (Stems::Vocals, "Vocals"),
                            (Stems::Instrumental, "Instrumental"),
                            (Stems::Both, "Both"),
                        ]
                        .map(|(stems, label)| {
                            choice(label, label, self.settings.stems == stems).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.settings.stems = stems;
                                    this.save_settings(cx);
                                }),
                            )
                        }),
                    ),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(
                        button(
                            "toggle-export",
                            if self.show_export_options {
                                "Hide output options"
                            } else {
                                "Output options"
                            },
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_export_options = !this.show_export_options;
                            cx.notify();
                        })),
                    )
                    .child(muted(format!(
                        "{} · {}",
                        match self.settings.format {
                            Format::Wav => "16-bit WAV",
                            Format::Flac => "FLAC",
                        },
                        if self.settings.output.is_some() {
                            "Custom folder"
                        } else {
                            "Next to the original"
                        }
                    ))),
            )
            .when(self.show_export_options, |page| {
                page.child(self.output_settings(cx))
            })
            .child(actions)
            .when_some(
                self.featured_job
                    .and_then(|id| self.jobs.iter().find(|job| job.id == id)),
                |page, job| page.child(self.processing_panel(job, cx)),
            )
    }

    fn setup_screen(&self, cx: &mut Context<Self>) -> Div {
        let active = self.checking_installation || self.setup_stage.is_some();
        let details = match self.setup_stage {
            Some(SetupStage::Checking) => "Checking the tools installed on this device".into(),
            Some(SetupStage::InstallingTools) => "Downloading and verifying the Windows audio and storage tools".into(),
            Some(SetupStage::InstallingPython) => "Preparing the local Python environment".into(),
            Some(SetupStage::InstallingGpu) => "Installing and testing the NVIDIA worker".into(),
            Some(SetupStage::InstallingCpu) => "Installing and testing the CPU worker".into(),
            Some(SetupStage::DownloadingModel(bytes)) => format!("Downloading Kim Vocal 2 · {:.1} MB received", bytes as f64 / 1_000_000.),
            Some(SetupStage::VerifyingModel) => "Verifying the starter model checkpoint".into(),
            None if self.checking_installation => "Checking this device for an existing installation".into(),
            None if self.setup_complete => "The separation engine and starter model are ready".into(),
            None if self.setup_error.is_some() => "Setup stopped. Retry or copy the error details.".into(),
            None => self.notice.clone().unwrap_or_else(|| "SPLITR needs a local separation engine and the Kim Vocal 2 model. The first download requires internet access.".into()),
        };
        let mut steps = div().flex().flex_col().gap_1();
        for (index, label) in [
            "System tools",
            "Separation engine",
            "Starter model",
            "Model verification",
        ]
        .into_iter()
        .enumerate()
        {
            let done = index < self.setup_steps_done as usize;
            let current = index == self.setup_steps_done as usize;
            let state = if done {
                "Complete"
            } else if current && active {
                "In progress"
            } else if current && self.setup_error.is_some() {
                "Stopped"
            } else {
                "Waiting"
            };
            steps = steps.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .py_2()
                    .child(div().text_sm().child(label))
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(if done || current && active {
                                ACCENT
                            } else {
                                MUTED
                            }))
                            .child(state),
                    ),
            );
        }
        let mut actions = div().flex().flex_wrap().gap_2();
        if self.setup_complete {
            actions = actions.child(
                button("continue-setup", "Continue to SPLITR", true)
                    .on_click(cx.listener(|this, _, _, cx| this.finish_setup(cx))),
            );
        } else if self.setup_stage.is_some() {
            actions = actions.child(
                button("cancel-setup", "Cancel setup", false)
                    .on_click(cx.listener(|this, _, _, _| this.cancel_setup())),
            );
        } else if !active {
            actions = actions.child(
                button(
                    "setup-separation",
                    if self.setup_error.is_some() {
                        "Retry setup"
                    } else {
                        "Set up separation"
                    },
                    true,
                )
                .on_click(cx.listener(|this, _, _, cx| this.setup_separation(cx))),
            );
        }
        if let Some(error) = self.setup_error.clone() {
            actions = actions.child(
                button("copy-setup-details", "Copy details", false).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.copy_with_feedback(error.clone(), "Setup details copied", cx);
                    },
                )),
            );
        }
        div()
            .relative()
            .size_full()
            .font_family("IBM Plex Sans")
            .bg(rgb(BACKGROUND))
            .text_color(rgb(TEXT))
            .child(
                div()
                    .id("setup-workspace")
                    .size_full()
                    .overflow_y_scroll()
                    .px_4()
                    .py_6()
                    .child(
                        div()
                            .mx_auto()
                            .w_full()
                            .max_w(px(620.))
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(ACCENT))
                                    .child("SPLITR"),
                            )
                            .child(
                                div()
                                    .text_3xl()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child("Set up separation"),
                            )
                            .child(muted(details))
                            .child(
                                card()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(div().text_sm().child("Installation progress"))
                                            .child(muted(format!(
                                                "{} of 4 steps complete",
                                                self.setup_steps_done
                                            ))),
                                    )
                                    .child(div().flex().gap_2().children((0..4).map(|index| {
                                        let complete = index < self.setup_steps_done;
                                        let working = index == self.setup_steps_done && active;
                                        div().flex_1().min_w_0().child(if working {
                                            activity_bar("setup-progress")
                                        } else {
                                            progress_bar(if complete { 100 } else { 0 })
                                        })
                                    })))
                                    .child(steps),
                            )
                            .child(actions),
                    ),
            )
            .when_some(self.toast, |root, (message, _)| root.child(toast(message)))
    }

    fn processing_panel(&self, job: &Job, cx: &mut Context<Self>) -> Div {
        let queued = self
            .jobs
            .iter()
            .filter(|job| matches!(job.status, JobStatus::Queued))
            .count();
        let id = job.id;
        card()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(filename(&job.input)),
                    )
                    .child(muted(format!("{queued} queued"))),
            )
            .child(muted(format!("{} · {}", job.model.name, job_status(job))))
            .when(
                matches!(job.status, JobStatus::Running(_) | JobStatus::Completed(_)),
                |panel| panel.child(job_progress(job)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .when(
                        matches!(job.status, JobStatus::Running(_)) && !job.cancel_requested,
                        |row| {
                            row.child(
                                button(("stop-current-job", id), "Cancel separation", false)
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.cancel(id, cx)),
                                    ),
                            )
                        },
                    )
                    .when_some(
                        match &job.status {
                            JobStatus::Completed(stems) => stems
                                .first()
                                .and_then(|path| path.parent())
                                .map(std::path::Path::to_path_buf),
                            _ => None,
                        },
                        |row, directory| {
                            row.child(
                                button(("open-current-output", id), "Open output folder", false)
                                    .on_click(move |_, _, cx| cx.open_with_system(&directory)),
                            )
                        },
                    )
                    .child(
                        button(("view-current-job", id), "Open Jobs", false).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.job_filter = this.jobs.iter().find(|job| job.id == id).map_or(
                                    JobFilter::Queue,
                                    |job| match job.status {
                                        JobStatus::Completed(_) => JobFilter::Completed,
                                        JobStatus::Failed(_) | JobStatus::Cancelled => {
                                            JobFilter::Failed
                                        }
                                        _ => JobFilter::Queue,
                                    },
                                );
                                this.page = Page::Jobs;
                                cx.notify();
                            },
                        )),
                    ),
            )
    }

    fn output_settings(&self, cx: &mut Context<Self>) -> Div {
        card()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_sm().child("Folder"))
            .child(muted(
                self.settings
                    .output
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| "Same folder as the input file".into()),
            ))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        button("output-folder", "Choose folder", false)
                            .on_click(cx.listener(|this, _, _, cx| this.choose_output(cx))),
                    )
                    .when(self.settings.output.is_some(), |row| {
                        row.child(button("reset-output", "Use input folder", false).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.settings.output = None;
                                this.save_settings(cx);
                            }),
                        ))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pt_3()
                    .mt_1()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(div().text_sm().mr_2().child("Format"))
                    .child(
                        choice("wav", "WAV", self.settings.format == Format::Wav).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.settings.format = Format::Wav;
                                this.save_settings(cx);
                            }),
                        ),
                    )
                    .child(
                        choice("flac", "FLAC", self.settings.format == Format::Flac).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.settings.format = Format::Flac;
                                this.save_settings(cx);
                            }),
                        ),
                    ),
            )
    }

    fn models_page(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div().flex().flex_col().gap_3();
        for model in &self.catalog {
            let download = model.clone();
            let import = model.clone();
            let id = model.id.clone();
            let installed = self.installed.contains(&id);
            let selected = self.selected.as_ref() == Some(&id);
            let current_install = self.installing.as_ref() == Some(&id);
            let score = |benchmark: &Option<splitr_core::models::Benchmark>| {
                benchmark
                    .as_ref()
                    .map(|score| format!("{} dB · {} · {}", score.db, score.dataset, score.method))
                    .unwrap_or_else(|| "N/A".into())
            };
            list = list.child(
                card()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when(selected, |card| {
                        card.border_l_2().border_color(rgb(0x666073))
                    })
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(model.name.clone()),
                    )
                    .child(muted(format!(
                        "{} · {} · {}",
                        model.architecture, model.creator, model.download_size
                    )))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_4()
                            .child(muted(format!("Vocal SDR  {}", score(&model.vocals_sdr))))
                            .child(muted(format!(
                                "Instrumental SDR  {}",
                                score(&model.instrumental_sdr)
                            ))),
                    )
                    .child(muted(model.license.clone()))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .items_center()
                            .pt_3()
                            .mt_1()
                            .border_t_1()
                            .border_color(rgb(BORDER))
                            .flex_wrap()
                            .child(button(format!("source-{id}"), "Source", false).on_click({
                                let source = model.source.clone();
                                move |_, _, cx| cx.open_url(&source)
                            }))
                            .when(selected, |row| row.child(muted("Selected")))
                            .when(installed, |row| {
                                row.child(
                                    button(format!("select-{id}"), "Use model", true).on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            this.selected = Some(id.clone());
                                            this.page = Page::Separate;
                                            cx.notify();
                                        }),
                                    ),
                                )
                            })
                            .when(current_install, |row| {
                                row.child(muted("Installing and verifying…"))
                            })
                            .when(current_install && self.download_abort.is_some(), |row| {
                                row.child(
                                    button("cancel-download", "Cancel download", false).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            if let Some(download) = this.download_abort.take() {
                                                download.abort();
                                                cx.notify();
                                            }
                                        }),
                                    ),
                                )
                            })
                            .when(
                                !installed
                                    && self.installing.is_none()
                                    && self.setup_stage.is_none(),
                                |row| {
                                    row.child(
                                        button(
                                            format!("download-{}", download.id),
                                            "Download model",
                                            true,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.install(download.clone(), None, cx)
                                            }),
                                        ),
                                    )
                                    .when(
                                        !model.is_worker_model(),
                                        |row| {
                                            row.child(
                                                button(
                                                    format!("import-{}", import.id),
                                                    "Import ONNX",
                                                    false,
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.import_model(import.clone(), cx)
                                                })),
                                            )
                                        },
                                    )
                                },
                            ),
                    ),
            );
        }
        list
    }

    fn jobs_page(&self, cx: &mut Context<Self>) -> Div {
        let mut tabs = div().flex().flex_wrap().gap_2();
        for (filter, label) in [
            (JobFilter::Queue, "Queue"),
            (JobFilter::Completed, "Completed"),
            (JobFilter::Failed, "Failed / Cancelled"),
        ] {
            let count = self
                .jobs
                .iter()
                .filter(|job| filter.includes(&job.status))
                .count();
            tabs = tabs.child(
                choice(label, label, self.job_filter == filter)
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(count.to_string()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.job_filter = filter;
                        cx.notify();
                    })),
            );
        }
        let visible = self
            .jobs
            .iter()
            .rev()
            .filter(|job| self.job_filter.includes(&job.status));
        let mut list = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(tabs)
            .when(visible.clone().next().is_none(), |list| {
                list.child(card().child(muted(match self.job_filter {
                    JobFilter::Queue => "No jobs in the queue",
                    JobFilter::Completed => "No completed jobs yet",
                    JobFilter::Failed => "No failed or cancelled jobs",
                })))
            })
            .when(self.playback.is_some(), |list| {
                list.child(
                    button("stop-stem", "Stop playback", false).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.playback = None;
                            cx.notify();
                        },
                    )),
                )
            });
        for job in visible {
            let id = job.id;
            let active = matches!(job.status, JobStatus::Queued | JobStatus::Running(_));
            let status = job_status(job);
            let mut item =
                card()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(filename(&job.input)),
                    )
                    .child(muted(format!("{} · {status}", job.model.name)))
                    .when(
                        matches!(job.status, JobStatus::Running(_) | JobStatus::Completed(_)),
                        |item| item.child(job_progress(job)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .flex_wrap()
                            .when(active && !job.cancel_requested, |row| {
                                row.child(button(("cancel", id), "Cancel", false).on_click(
                                    cx.listener(move |this, _, _, cx| this.cancel(id, cx)),
                                ))
                            })
                            .when(!active, |row| {
                                row.child(button(("repeat", id), "Run again", false).on_click(
                                    cx.listener(move |this, _, _, cx| this.repeat(id, cx)),
                                ))
                            }),
                    );
            if let JobStatus::Completed(stems) = &job.status {
                for (index, path) in stems.iter().cloned().enumerate() {
                    item = item.child(
                        div()
                            .flex()
                            .gap_3()
                            .items_center()
                            .child(muted(filename(&path)))
                            .child(
                                button(("play-stem", id * 2 + index as u64), "Play", false)
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.preview(&path, cx)),
                                    ),
                            ),
                    );
                }
                if let Some(directory) = stems.first().and_then(|path| path.parent()) {
                    let directory = directory.to_owned();
                    item = item.child(
                        button(("reveal", id), "Show output", false)
                            .on_click(move |_, _, cx| cx.open_with_system(&directory)),
                    );
                }
            }
            if let JobStatus::Failed(error) = &job.status {
                let error = error.clone();
                item = item.child(
                    button(("diagnostics", id), "Copy diagnostics", false).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.copy_with_feedback(error.clone(), "Diagnostics copied", cx);
                        },
                    )),
                );
            }
            list = list.child(item);
        }
        list
    }
}

fn progress_bar(percent: u8) -> Div {
    div()
        .h(px(6.))
        .w_full()
        .rounded_sm()
        .overflow_hidden()
        .bg(rgb(BORDER))
        .child(
            div()
                .h_full()
                .w(gpui::relative(percent as f32 / 100.))
                .bg(rgb(ACCENT)),
        )
}

fn activity_bar(id: impl Into<gpui::ElementId>) -> Div {
    const BAND_WIDTH: f32 = 0.25;
    div()
        .relative()
        .h(px(6.))
        .w_full()
        .rounded_sm()
        .overflow_hidden()
        .bg(rgb(BORDER))
        .child(
            div()
                .absolute()
                .top_0()
                .h_full()
                .w(gpui::relative(BAND_WIDTH))
                .bg(rgb(ACCENT))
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

fn toast(message: &'static str) -> Div {
    div()
        .absolute()
        .top_4()
        .right_4()
        .rounded_md()
        .border_1()
        .border_color(rgb(BORDER))
        .bg(rgb(PANEL))
        .shadow_md()
        .px_4()
        .py_2()
        .text_sm()
        .text_color(rgb(TEXT))
        .child(message)
}

fn job_status(job: &Job) -> String {
    match &job.status {
        JobStatus::Queued => "Queued".into(),
        JobStatus::Running(_) if job.cancel_requested => "Cancelling…".into(),
        JobStatus::Running(Stage::Preparing) => {
            "Checking source audio and loading model settings".into()
        }
        JobStatus::Running(Stage::Separating) => "Starting the separation engine".into(),
        JobStatus::Running(Stage::ProcessingChunks(percent)) => {
            format!("Separating audio · {percent}% of current inference pass")
        }
        JobStatus::Running(Stage::RetryingOnCpu) => "GPU unavailable · retrying on CPU".into(),
        JobStatus::Running(Stage::WritingOutput) => "Writing vocal and instrumental stems".into(),
        JobStatus::Running(Stage::CheckingOutput) => "Checking exported stems".into(),
        JobStatus::Completed(_) => "Completed".into(),
        JobStatus::Failed(error) => format!(
            "Failed · {}",
            error.lines().next().unwrap_or("Separation failed")
        ),
        JobStatus::Cancelled => "Cancelled".into(),
    }
}

fn job_progress(job: &Job) -> Div {
    let (complete, inference) = match job.status {
        JobStatus::Running(Stage::Preparing) => (0, None),
        JobStatus::Running(Stage::Separating | Stage::RetryingOnCpu) => (1, None),
        JobStatus::Running(Stage::ProcessingChunks(percent)) => (1, Some(percent)),
        JobStatus::Running(Stage::WritingOutput | Stage::CheckingOutput) => (2, None),
        JobStatus::Completed(_) => (3, None),
        _ => (0, None),
    };
    let mut tracks = div().flex().gap_2();
    for (index, label) in ["Prepare", "Separate", "Export"].into_iter().enumerate() {
        let percent = if index < complete {
            100
        } else if index == 1 {
            inference.unwrap_or(0)
        } else {
            0
        };
        tracks = tracks.child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    if index == complete
                        && inference.is_none()
                        && matches!(job.status, JobStatus::Running(_))
                    {
                        activity_bar(("job-progress", job.id))
                    } else {
                        progress_bar(percent)
                    },
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(if index <= complete { ACCENT } else { MUTED }))
                        .child(label),
                ),
        );
    }
    tracks
}

impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.needs_setup() {
            return self.setup_screen(cx);
        }
        let narrow = window.viewport_size().width < px(760.);
        let (title, description, body) = match self.page {
            Page::Separate => (
                "Separate",
                "Extract vocals and instrumentals from audio on this device",
                self.separate_page(cx),
            ),
            Page::Models => (
                "Models",
                "Install or import a model for local separation",
                self.models_page(cx),
            ),
            Page::Jobs => (
                "Jobs",
                "Track separation and listen to exported stems",
                self.jobs_page(cx),
            ),
            Page::Settings => (
                "Settings",
                "Choose the defaults for exported stems",
                section("Audio export").child(self.output_settings(cx)),
            ),
        };
        div()
            .relative()
            .size_full()
            .font_family("IBM Plex Sans")
            .flex()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(TEXT))
            .child(self.sidebar(cx))
            .child(
                div()
                    .id("workspace")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .mx_auto()
                            .w_full()
                            .max_w(px(1320.))
                            .px(px(if narrow { 16. } else { 32. }))
                            .py_6()
                            .flex()
                            .flex_col()
                            .gap_5()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .pb_4()
                                    .border_b_1()
                                    .border_color(rgb(BORDER))
                                    .child(
                                        div()
                                            .text_3xl()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .child(title),
                                    )
                                    .child(muted(description)),
                            )
                            .when_some(self.notice.clone(), |page, notice| {
                                page.child(
                                    card()
                                        .flex()
                                        .flex_wrap()
                                        .gap_3()
                                        .justify_between()
                                        .items_start()
                                        .child(muted(notice).min_w(px(200.)).flex_1())
                                        .child(button("dismiss", "Dismiss", false).on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.notice = None;
                                                cx.notify();
                                            }),
                                        )),
                                )
                            })
                            .child(body),
                    ),
            )
            .when_some(self.toast, |root, (message, _)| root.child(toast(message)))
    }
}
