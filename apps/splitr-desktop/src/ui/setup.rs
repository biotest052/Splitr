use gpui::{Context, Div, div, prelude::*, px, rgb};
use splitr_core::worker::SetupStage;

use crate::app::Desktop;
use crate::widgets::*;

impl Desktop {
    pub(super) fn setup_screen(&self, cx: &mut Context<Self>) -> Div {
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
        let mut steps = panel().flex().flex_col();
        for (index, name) in [
            "System tools",
            "Separation engine",
            "Starter model",
            "Model verification",
        ]
        .into_iter()
        .enumerate()
        {
            let done = index < usize::from(self.setup_steps_done);
            let current = index == usize::from(self.setup_steps_done);
            let (state, color) = if done {
                ("Complete", stem_color("Instrumental"))
            } else if current && active {
                ("In progress", stem_color("Vocals"))
            } else if current && self.setup_error.is_some() {
                ("Stopped", theme().error)
            } else {
                ("Waiting", theme().muted)
            };
            if index > 0 {
                steps = steps.child(divider());
            }
            steps = steps.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .px_4()
                    .py_3()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .gap_2()
                            .child(label(name, theme().text))
                            .child(label(state, color)),
                    )
                    .when(current && active, |step| {
                        step.child(activity_bar("setup-progress", stem_color("Vocals")))
                    }),
            );
        }
        let mut actions = div().flex().flex_wrap().justify_end().gap_2();
        if let Some(error) = self.setup_error.clone() {
            actions = actions.child(
                button("copy-setup-details", "Copy details", Tone::Quiet).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.copy_with_feedback(error.clone(), "Setup details copied", cx);
                    },
                )),
            );
        }
        if self.setup_complete {
            actions = actions.child(
                button("continue-setup", "Continue to SPLITR", Tone::Primary)
                    .on_click(cx.listener(|this, _, _, cx| this.finish_setup(cx))),
            );
        } else if self.setup_stage.is_some() {
            actions = actions.child(
                button("cancel-setup", "Cancel setup", Tone::Secondary)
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
                    Tone::Primary,
                )
                .on_click(cx.listener(|this, _, _, cx| this.setup_separation(cx))),
            );
        }
        div()
            .relative()
            .size_full()
            .font_family("IBM Plex Sans")
            .bg(rgb(theme().background))
            .text_color(rgb(theme().text))
            .child(
                div()
                    .id("setup-workspace")
                    .size_full()
                    .overflow_y_scroll()
                    .px_4()
                    .py_8()
                    .child(
                        div()
                            .mx_auto()
                            .w_full()
                            .max_w(px(520.))
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(mark(3.))
                            .child(div().text_2xl().child("Set up separation"))
                            .child(muted(details))
                            .child(steps)
                            .child(actions),
                    ),
            )
            .when_some(self.toast, |root, (message, _)| root.child(toast(message)))
    }
}
