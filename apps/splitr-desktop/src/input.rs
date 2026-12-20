//! A minimal one-line text field (type, paste, backspace).

use gpui::{
    Context, EventEmitter, FocusHandle, KeyDownEvent, SharedString, Window, div, prelude::*, px,
    rgb, rgba,
};

use crate::widgets::theme;

pub struct Changed;

pub struct TextInput {
    pub text: String,
    placeholder: SharedString,
    focus: FocusHandle,
}

impl EventEmitter<Changed> for TextInput {}

impl TextInput {
    pub fn new(text: String, placeholder: &'static str, cx: &mut Context<Self>) -> Self {
        Self {
            text,
            placeholder: placeholder.into(),
            focus: cx.focus_handle().tab_stop(true),
        }
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let command = key.modifiers.control || key.modifiers.platform;
        match key.key.as_str() {
            "backspace" if command => self.text.clear(),
            "backspace" => {
                self.text.pop();
            }
            "v" if command => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.text
                        .extend(text.chars().filter(|c| !c.is_control()).take(200));
                }
            }
            _ => match &key.key_char {
                Some(typed) if !command && !typed.chars().any(char::is_control) => {
                    self.text.push_str(typed)
                }
                _ => return,
            },
        }
        cx.stop_propagation();
        cx.emit(Changed);
        cx.notify();
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme();
        let focused = self.focus.is_focused(window);
        div()
            .id("text-input")
            .track_focus(&self.focus)
            .key_context("TextInput")
            .on_key_down(cx.listener(Self::key))
            .on_click(cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)))
            .flex()
            .items_center()
            .h_8()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .px_3()
            .rounded_lg()
            .border_1()
            .border_color(if focused {
                rgb(colors.secondary)
            } else {
                rgba(colors.hairline)
            })
            .bg(rgb(colors.background))
            .text_sm()
            .cursor_text()
            .child(if self.text.is_empty() && !focused {
                div()
                    .text_color(rgb(colors.muted))
                    .child(self.placeholder.clone())
            } else {
                div().child(self.text.clone())
            })
            .when(focused, |input| {
                input.child(div().w(px(1.)).h_4().bg(rgb(colors.text)))
            })
    }
}
