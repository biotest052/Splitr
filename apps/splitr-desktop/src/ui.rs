use gpui::{Context, Div, ExternalPaths, Stateful, Window, div, prelude::*, px, rgb};
use splitr_core::separation::Stage;
use splitr_core::settings::Format;
use splitr_core::worker::SetupStage;

use crate::app::{Desktop, InputStatus, JobFilter, JobStatus, Page, filename};

const BACKGROUND: u32 = 0x121117;
const SIDEBAR: u32 = 0x17151e;
const PANEL: u32 = 0x201e29;
const BORDER: u32 = 0x353142;
const TEXT: u32 = 0xf2eff8;
const MUTED: u32 = 0xb7afc6;
const ACCENT: u32 = 0xc3acff;
const SELECTED: u32 = 0x362b4c;

fn section(title: &'static str) -> Div {
    div().flex().flex_col().gap_3().child(
        div()
            .text_base()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child(title),
    )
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

fn button(id: impl Into<gpui::ElementId>, text: &'static str, primary: bool) -> Stateful<Div> {
    div()
        .id(id)
        .rounded_md()
        .border_1()
        .border_color(rgb(if primary { ACCENT } else { BORDER }))
        .px_3()
        .py_2()
        .cursor_pointer()
        .text_sm()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .bg(rgb(if primary { ACCENT } else { PANEL }))
        .text_color(rgb(if primary { BACKGROUND } else { TEXT }))
        .hover(|style| style.bg(rgb(if primary { 0xd7c8ff } else { SELECTED })))
        .child(text)
}

impl Desktop {
    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let compact = self.settings.compact_sidebar;
        let mut sidebar = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .h_full()
            .w(px(if compact { 74. } else { 190. }))
            .bg(rgb(SIDEBAR))
            .border_r_1()
            .border_color(rgb(BORDER))
            .px_3()
            .py_5()
            .gap_2()
            .child(
                div()
                    .px_2()
                    .pb_5()
                    .text_lg()
                    .text_color(rgb(ACCENT))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(if compact { "S" } else { "SPLITR" }),
            );
        for (page, name, icon) in [
            (Page::Separate, "Separate", "≋"),
            (Page::Models, "Models", "◇"),
            (Page::Jobs, "Jobs", "≡"),
            (Page::Settings, "Settings", "⚙"),
        ] {
            let selected = self.page == page;
            sidebar = sidebar.child(
                div()
                    .id(name)
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_2()
                    .py_2()
                    .cursor_pointer()
                    .rounded_md()
                    .text_sm()
                    .bg(rgb(if selected { SELECTED } else { SIDEBAR }))
                    .text_color(rgb(if selected { ACCENT } else { MUTED }))
                    .hover(|style| style.bg(rgb(SELECTED)))
                    .child(div().w_5().text_lg().child(icon))
                    .when(!compact, |row| row.child(name))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.page = page;
                        cx.notify();
                    })),
            );
        }
        sidebar.child(div().flex_1()).child(
            button(
                "sidebar-width",
                if compact { "»" } else { "« Collapse" },
                false,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings.compact_sidebar = !this.settings.compact_sidebar;
                this.save_settings(cx);
            })),
        )
    }

    fn separate_page(&self, cx: &mut Context<Self>) -> Div {
        let dropzone = div()
            .id("audio-drop")
            .rounded_xl()
            .border_1()
            .border_dashed()
            .border_color(rgb(0x675481))
            .bg(rgb(0x252031))
            .py_6()
            .px_4()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .on_drop(cx.listener(|this, files: &ExternalPaths, _, cx| {
                this.add_paths(files.paths().to_vec(), cx)
            }))
            .child(div().text_color(rgb(ACCENT)).text_2xl().child("≋"))
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Drop audio files here"),
            )
            .child(muted("WAV, FLAC, MP3, M4A, AAC, OGG and AIFF"))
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
                    .child(muted(model.map_or(
                        "Install a model from the library to get started.".into(),
                        |model| format!("{} · Vocals / Instrumental", model.architecture),
                    ))),
            )
            .child(
                button("browse-models", "Browse models", false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.page = Page::Models;
                        cx.notify();
                    },
                )),
            );

        let needs_setup = !self.worker_ready || self.installed.is_empty();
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
            .when(!ready && !needs_setup, |row| {
                row.child(muted("Add readable audio to start."))
            })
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
            .when(!self.jobs.is_empty(), |row| {
                row.child(
                    button("view-jobs", "View jobs", false).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.page = Page::Jobs;
                            cx.notify();
                        },
                    )),
                )
            });

        div()
            .flex()
            .flex_col()
            .gap_5()
            .when(needs_setup || self.setup_stage.is_some(), |page| {
                page.child(self.setup_card(cx))
            })
            .child(dropzone)
            .when(!self.inputs.is_empty(), |page| page.child(inputs))
            .child(section("Model").child(model_card))
            .when(model.is_some(), |page| {
                page.child(section("Separation mode").child(card().child("Vocals / Instrumental")))
            })
            .child(section("Output").child(self.output_settings(cx)))
            .child(actions)
    }

    fn setup_card(&self, cx: &mut Context<Self>) -> Div {
        let content = match self.setup_stage {
            Some(SetupStage::Checking) => "Checking the separation engine…",
            Some(SetupStage::InstallingTools) => "Installing Windows audio and storage tools…",
            Some(SetupStage::InstallingPython) => "Installing Python for the separation engine…",
            Some(SetupStage::InstallingGpu) => "Installing the NVIDIA separation engine…",
            Some(SetupStage::InstallingCpu) => "Installing the CPU separation engine…",
            Some(SetupStage::DownloadingModel) => "Downloading and verifying Kim Vocal 2…",
            None if self.setup_error.as_ref().is_some_and(|error| {
                error.contains("offline mode")
                    || error.contains("Could not resolve host")
                    || error.contains("failed to lookup address")
            }) =>
            {
                "Setup needs an internet connection. Connect and try again."
            }
            None if self.setup_error.is_some() => {
                "Setup could not finish. Copy the details for troubleshooting."
            }
            None => {
                "Install the separation engine and Kim Vocal 2. First-time setup requires internet access."
            }
        };
        card()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("First-time setup"),
            )
            .child(muted(content))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .when(self.setup_stage.is_some(), |row| {
                        row.child(
                            button("cancel-setup", "Cancel setup", false)
                                .on_click(cx.listener(|this, _, _, _| this.cancel_setup())),
                        )
                    })
                    .when(
                        self.setup_stage.is_none() && self.installing.is_none(),
                        |row| {
                            row.child(
                                button("setup-separation", "Set up separation", true).on_click(
                                    cx.listener(|this, _, _, cx| this.setup_separation(cx)),
                                ),
                            )
                        },
                    )
                    .when_some(self.setup_error.clone(), |row, details| {
                        row.child(
                            button("copy-setup-details", "Copy details", false).on_click(
                                move |_, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                        details.clone(),
                                    ));
                                },
                            ),
                        )
                    }),
            )
    }

    fn output_settings(&self, cx: &mut Context<Self>) -> Div {
        card()
            .flex()
            .flex_col()
            .gap_3()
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
                    })
                    .child(
                        button("wav", "WAV", self.settings.format == Format::Wav).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.settings.format = Format::Wav;
                                this.save_settings(cx);
                            }),
                        ),
                    )
                    .child(
                        button("flac", "FLAC", self.settings.format == Format::Flac).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.settings.format = Format::Flac;
                                this.save_settings(cx);
                            }),
                        ),
                    ),
            )
    }

    fn models_page(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div().flex().flex_col().gap_4();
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
                    .gap_3()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(model.name.clone()),
                    )
                    .child(muted(format!(
                        "{}  ·  {}  ·  ONNX  ·  {}",
                        model.architecture, model.creator, model.download_size
                    )))
                    .child(muted("Vocals / Instrumental"))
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
                            .flex_wrap()
                            .child(button(format!("source-{id}"), "Source", false).on_click({
                                let source = model.source.clone();
                                move |_, _, cx| cx.open_url(&source)
                            }))
                            .when(selected, |row| {
                                row.child(muted("Selected · Verified checkpoint"))
                            })
                            .when(installed && !selected, |row| {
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
                                    .child(
                                        button(
                                            format!("import-{}", import.id),
                                            "Import ONNX",
                                            false,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.import_model(import.clone(), cx)
                                            }),
                                        ),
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
            tabs =
                tabs.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(button(label, label, self.job_filter == filter).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.job_filter = filter;
                                cx.notify();
                            }),
                        ))
                        .child(muted(count.to_string())),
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
                    JobFilter::Queue => "No jobs in the queue.",
                    JobFilter::Completed => "No completed jobs yet.",
                    JobFilter::Failed => "No failed or cancelled jobs.",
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
            let status = match &job.status {
                JobStatus::Queued => "Queued".into(),
                JobStatus::Running(_) if job.cancel_requested => "Cancelling…".into(),
                JobStatus::Running(Stage::Preparing) => "Preparing audio and model…".into(),
                JobStatus::Running(Stage::Separating) => "Separating audio…".into(),
                JobStatus::Running(Stage::RetryingOnCpu) => {
                    "GPU unavailable · retrying on CPU…".into()
                }
                JobStatus::Running(Stage::CheckingOutput) => "Checking exported stems…".into(),
                JobStatus::Completed(_) => "Completed".into(),
                JobStatus::Failed(error) => format!(
                    "Failed · {}",
                    error.lines().next().unwrap_or("Separation failed")
                ),
                JobStatus::Cancelled => "Cancelled".into(),
            };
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
                            .on_click(move |_, _, cx| cx.reveal_path(&directory)),
                    );
                }
            }
            if let JobStatus::Failed(error) = &job.status {
                let error = error.clone();
                item = item.child(
                    button(("diagnostics", id), "Copy diagnostics", false).on_click(
                        move |_, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(error.clone()))
                        },
                    ),
                );
            }
            list = list.child(item);
        }
        list
    }
}

impl Render for Desktop {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, description, body) = match self.page {
            Page::Separate => (
                "Separate",
                "Extract vocals and instrumentals from your music.",
                self.separate_page(cx),
            ),
            Page::Models => (
                "Model Library",
                "Install a verified checkpoint for local separation.",
                self.models_page(cx),
            ),
            Page::Jobs => (
                "Jobs",
                "Track separation and listen to your exported stems.",
                self.jobs_page(cx),
            ),
            Page::Settings => (
                "Settings",
                "Choose your default output folder and format.",
                section("Audio export").child(self.output_settings(cx)),
            ),
        };
        div()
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
                            .max_w(px(890.))
                            .p_6()
                            .flex()
                            .flex_col()
                            .gap_5()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_3xl()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(title),
                                    )
                                    .child(muted(description)),
                            )
                            .when_some(self.notice.clone(), |page, notice| {
                                page.child(
                                    card()
                                        .flex()
                                        .gap_3()
                                        .justify_between()
                                        .child(muted(notice))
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
    }
}
