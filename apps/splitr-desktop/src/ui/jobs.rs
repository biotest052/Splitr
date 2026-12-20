use gpui::{Context, Div, ExternalDragPayload, FileDragPaths, Window, div, prelude::*, px, rgb};
use splitr_core::separation::Stage;
use std::path::PathBuf;

use super::id;
use crate::app::{Desktop, Job, JobFilter, JobStatus, filename};
use crate::widgets::*;

/// A stem being dragged, shown under the pointer and dropped into other apps.
#[derive(Clone)]
pub(super) struct DraggedFile(pub PathBuf);

impl Render for DraggedFile {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        panel()
            .px_3()
            .py_1()
            .text_sm()
            .text_color(rgb(theme().text))
            .child(filename(&self.0))
    }
}

/// A stem name that can be dragged out as its file (Wayland and Windows).
pub(super) fn drag_handle(
    key: String,
    name: String,
    stem: &str,
    path: PathBuf,
) -> impl IntoElement {
    div()
        .id(id(key))
        .text_sm()
        .truncate()
        .cursor_grab()
        .text_color(rgb(stem_color(stem)))
        .child(name)
        .on_drag(DraggedFile(path), |file, _, _, cx| cx.new(|_| file.clone()))
        .external_drag_payload(|file: &DraggedFile, _, _| {
            Some(ExternalDragPayload::Files(FileDragPaths::new([(
                file.0.clone(),
                false,
            )])))
        })
}

impl Desktop {
    pub(super) fn job_card(&self, job: &Job, cx: &mut Context<Self>) -> Div {
        let colors = theme();
        let number = job.id;
        let active = matches!(job.status, JobStatus::Queued | JobStatus::Running(_));
        let status_color = if matches!(job.status, JobStatus::Failed(_)) {
            colors.error
        } else {
            colors.muted
        };
        let action = |name: &str, text: &'static str, tone| {
            button(id(format!("{name}-{number}")), text, tone)
        };
        let mut actions = div().flex().flex_wrap().justify_end().gap_2();
        if !active {
            actions = actions.child(
                action("delete", "Remove", Tone::Quiet)
                    .on_click(cx.listener(move |this, _, _, cx| this.delete_job(number, cx))),
            );
        }
        if let JobStatus::Failed(error) = &job.status {
            let error = error.clone();
            actions = actions.child(
                action("diagnostics", "Copy diagnostics", Tone::Quiet).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.copy_with_feedback(error.clone(), "Diagnostics copied", cx);
                    },
                )),
            );
        }
        if let JobStatus::Completed(stems) = &job.status
            && let Some(directory) = stems.first().and_then(|path| path.parent())
            && directory.is_dir()
        {
            let directory = directory.to_owned();
            actions = actions.child(
                action("reveal", "Open folder", Tone::Quiet)
                    .on_click(move |_, _, cx| cx.open_with_system(&directory)),
            );
        }
        if active && !job.cancel_requested {
            actions = actions.child(
                action("cancel", "Cancel", Tone::Secondary)
                    .on_click(cx.listener(move |this, _, _, cx| this.cancel(number, cx))),
            );
        } else if !active {
            actions = actions.child(
                action("repeat", "Run again", Tone::Secondary)
                    .on_click(cx.listener(move |this, _, _, cx| this.repeat(number, cx))),
            );
        }
        if matches!(job.status, JobStatus::Completed(_)) {
            actions = actions.child(
                action("listen", "Listen", Tone::Primary)
                    .on_click(cx.listener(move |this, _, _, cx| this.listen(number, cx))),
            );
        }

        let mut detail = vec![job.model_name(), self.job_status(job)];
        if job.preview {
            detail.insert(0, "30 second preview".into());
        }
        let mut card = panel().flex().flex_col().gap_3().p_4().child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w(px(160.))
                        .flex_1()
                        .child(title(filename(&job.input)))
                        .child(label(detail.join(" · "), status_color)),
                )
                .child(actions),
        );
        if matches!(job.status, JobStatus::Running(_)) {
            card = card.child(job_progress(job));
        }
        if let JobStatus::Completed(stems) = &job.status {
            for (index, path) in stems.iter().enumerate() {
                let stem = job.label(index, path);
                card = card.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().w(px(88.)).flex_shrink_0().child(drag_handle(
                            format!("drag-{number}-{index}"),
                            stem.clone(),
                            &stem,
                            path.clone(),
                        )))
                        .child(self.file_player(
                            format!("stem-{number}-{index}"),
                            path,
                            stem_color(&stem),
                            cx,
                        )),
                );
            }
        }
        card
    }

    fn job_status(&self, job: &Job) -> String {
        match &job.status {
            JobStatus::Queued if self.paused => "Waiting to be resumed".into(),
            JobStatus::Queued => "Queued".into(),
            JobStatus::Running(_) if job.cancel_requested => "Cancelling…".into(),
            JobStatus::Running(stage) => {
                let step = match stage {
                    Stage::Preparing => "Preparing audio".into(),
                    Stage::Separating(_) => "Starting the separation engine".into(),
                    Stage::ProcessingChunks(percent) => format!("Separating · {percent}% of pass"),
                    Stage::RetryingOnCpu => "GPU unavailable · retrying on CPU".into(),
                    Stage::WritingOutput => "Writing stems".into(),
                    Stage::CheckingOutput => "Checking exported stems".into(),
                };
                let mut parts = vec![step];
                if job.models.len() > 1 {
                    parts.push(format!(
                        "model {} of {}",
                        job.model_index + 1,
                        job.models.len()
                    ));
                }
                let elapsed = job.started.map_or(0., |at| at.elapsed().as_secs_f64());
                parts.push(match self.estimate(job) {
                    Some(total) if total > elapsed + 1. => {
                        format!("about {} left", clock(total - elapsed))
                    }
                    _ => format!("{} elapsed", clock(elapsed)),
                });
                parts.join(" · ")
            }
            JobStatus::Completed(_) => job.took.map_or_else(
                || "Completed".into(),
                |took| format!("Completed in {}", clock(took)),
            ),
            JobStatus::Failed(error) => format!(
                "Failed · {}",
                error.lines().next().unwrap_or("Separation failed")
            ),
            JobStatus::Cancelled => "Cancelled".into(),
        }
    }

    pub(super) fn jobs_page(&self, cx: &mut Context<Self>) -> Div {
        let mut tabs = segments();
        for (filter, name) in [
            (JobFilter::Queue, "Queue"),
            (JobFilter::Completed, "Completed"),
            (JobFilter::Failed, "Failed or cancelled"),
        ] {
            let count = self
                .jobs
                .iter()
                .filter(|job| filter.includes(&job.status))
                .count();
            tabs = tabs.child(
                segment(name, self.job_filter == filter)
                    .child(name)
                    .child(muted(count.to_string()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.job_filter = filter;
                        cx.notify();
                    })),
            );
        }
        let wanted = self.search.read(cx).text.to_lowercase();
        let visible: Vec<&Job> = self
            .jobs
            .iter()
            .rev()
            .filter(|job| self.job_filter.includes(&job.status))
            .filter(|job| {
                filename(&job.input).to_lowercase().contains(&wanted)
                    || job.model_name().to_lowercase().contains(&wanted)
            })
            .collect();
        let finished = self
            .jobs
            .iter()
            .any(|job| !JobFilter::Queue.includes(&job.status));
        let mut list = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(tabs)
                    .when(finished, |bar| {
                        bar.child(
                            button("clear-history", "Clear history", Tone::Quiet).on_click(
                                cx.listener(|this, _, window, cx| this.clear_history(window, cx)),
                            ),
                        )
                    }),
            )
            .child(self.search.clone());
        if self.paused && self.job_filter == JobFilter::Queue && !visible.is_empty() {
            list = list.child(
                panel()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .p_4()
                    .child(muted("These were unfinished when SPLITR last closed"))
                    .child(
                        button("resume", "Resume queue", Tone::Primary)
                            .on_click(cx.listener(|this, _, _, cx| this.resume_queue(cx))),
                    ),
            );
        }
        if visible.is_empty() {
            list = list.child(panel().p_4().child(muted(if !wanted.is_empty() {
                "Nothing matches that search"
            } else {
                match self.job_filter {
                    JobFilter::Queue => "No jobs in the queue",
                    JobFilter::Completed => "No completed jobs yet",
                    JobFilter::Failed => "No failed or cancelled jobs",
                }
            })));
        }
        list.children(visible.into_iter().map(|job| self.job_card(job, cx)))
    }
}

/// Overall progress. Models of an ensemble share the middle of the bar.
fn job_progress(job: &Job) -> Div {
    let models = job.models.len().max(1) as f32;
    let index = job.model_index as f32;
    let (fraction, known) = match job.status {
        JobStatus::Running(Stage::Separating(_) | Stage::RetryingOnCpu) => {
            (0.05 + 0.85 * index / models, false)
        }
        JobStatus::Running(Stage::ProcessingChunks(percent)) => (
            0.05 + 0.85 * (index + f32::from(percent) / 100.) / models,
            true,
        ),
        JobStatus::Running(Stage::WritingOutput) => (0.92, false),
        JobStatus::Running(Stage::CheckingOutput) => (0.97, false),
        _ => (0.02, false),
    };
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(progress_bar(fraction, theme().text))
        // Something keeps moving while the worker reports no percentage.
        .when(!known, |bars| {
            bars.child(activity_bar(
                id(format!("working-{}", job.id)),
                theme().secondary,
            ))
        })
}
