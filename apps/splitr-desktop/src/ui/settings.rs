use gpui::{Context, Div, div, prelude::*};
use splitr_core::settings::{Format, Preset};

use super::id;
use crate::app::Desktop;
use crate::shortcuts::SHORTCUTS;
use crate::widgets::*;

impl Desktop {
    /// Quality, format and folder, shared by Separate and Settings.
    pub(super) fn output_rows(&self, cx: &mut Context<Self>) -> Div {
        let folder = self.settings.output.as_ref().map_or_else(
            || "Next to the original".into(),
            |path| path.display().to_string(),
        );
        let presets = [
            (Preset::Fast, "Fast"),
            (Preset::Balanced, "Balanced"),
            (Preset::Best, "Best"),
        ];
        div()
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
            .child(
                row("Format").child(segments().children(Format::ALL.map(|format| {
                    segment(format.label(), self.settings.format == format)
                        .child(format.label())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings.format = format;
                            this.save_settings(cx);
                        }))
                }))),
            )
            .child(divider())
            .child(
                row("Folder")
                    .child(label(folder, theme().text).flex_1().truncate())
                    .when(self.settings.output.is_some(), |row| {
                        row.child(button("reset-output", "Reset", Tone::Quiet).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.settings.output = None;
                                this.save_settings(cx);
                            }),
                        ))
                    })
                    .child(
                        button("output-folder", "Choose", Tone::Secondary)
                            .on_click(cx.listener(|this, _, _, cx| this.choose_output(cx))),
                    ),
            )
    }

    /// A two-way choice on its own row.
    fn choice_row(
        &self,
        name: &'static str,
        choices: [(bool, &'static str); 2],
        current: bool,
        set: fn(&mut Self, bool),
        cx: &mut Context<Self>,
    ) -> Div {
        row(name).child(segments().children(choices.map(|(value, text)| {
            segment(id(format!("{name}-{text}")), current == value)
                .child(text)
                .on_click(cx.listener(move |this, _, _, cx| {
                    set(this, value);
                    this.save_settings(cx);
                }))
        })))
    }

    pub(super) fn settings_page(&self, cx: &mut Context<Self>) -> Div {
        let example = self
            .settings
            .template
            .replace("{song}", "Night Drive")
            .replace("{stem}", "Vocals")
            .replace("{model}", "Kim Vocal 2");
        let files = panel()
            .flex()
            .flex_col()
            .child(self.output_rows(cx))
            .child(divider())
            .child(
                row("Names").child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .flex_1()
                        .min_w_0()
                        .child(self.template.clone())
                        .child(muted(format!(
                            "{{song}}, {{stem}} and {{model}} are replaced · {example}.{}",
                            self.settings.format.extension()
                        ))),
                ),
            );
        let behaviour = panel()
            .flex()
            .flex_col()
            .child(self.choice_row(
                "Theme",
                [(false, "Dark"), (true, "Light")],
                self.settings.light_theme,
                |this, value| this.settings.light_theme = value,
                cx,
            ))
            .child(divider())
            .child(self.choice_row(
                "When done",
                [(true, "Open folder"), (false, "Stay here")],
                self.settings.open_folder,
                |this, value| this.settings.open_folder = value,
                cx,
            ))
            .child(divider())
            .child(self.choice_row(
                "Notify",
                [(true, "On"), (false, "Off")],
                self.settings.notify,
                |this, value| this.settings.notify = value,
                cx,
            ));
        let mut shortcuts = panel()
            .flex()
            .flex_col()
            .py_2()
            .child(label("Keyboard shortcuts", theme().secondary).px_4().py_2());
        for (name, keys) in SHORTCUTS {
            shortcuts = shortcuts.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_4()
                    .py_1()
                    .child(label(*name, theme().text))
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .children(keys.iter().copied().map(keycap)),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_lg().child("Models"))
            .child(self.models_page(cx))
            .child(div().text_lg().child("Files"))
            .child(files)
            .child(behaviour)
            .child(shortcuts)
    }
}
