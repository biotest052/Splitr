use gpui::{App, KeyBinding, actions};

actions!(
    splitr,
    [
        OpenFiles,
        Start,
        PlayPause,
        SeekBack,
        SeekForward,
        ZoomIn,
        ZoomOut,
        Original,
        Dismiss,
        ShowSeparate,
        ShowModels,
        ShowJobs,
        ShowSettings,
        ToggleSidebar,
        FocusNext,
        FocusPrevious,
    ]
);

pub const CONTEXT: &str = "Splitr";

/// What Settings lists. Keep in step with `bind`.
pub const SHORTCUTS: &[(&str, &[&str])] = &[
    ("Add files", &["Ctrl", "O"]),
    ("Start separation", &["Ctrl", "Enter"]),
    ("Play or pause", &["Space"]),
    ("Back or forward 5 seconds", &["←", "→"]),
    ("Zoom the mixer", &["+", "−"]),
    ("Switch original and stems", &["A"]),
    ("Move between controls", &["Tab"]),
    ("Close or stop", &["Esc"]),
    ("Switch page", &["Ctrl", "1–4"]),
    ("Collapse sidebar", &["Ctrl", "B"]),
];

/// Linux and Windows bindings; a macOS build would want Cmd.
pub fn bind(cx: &mut App) {
    let anywhere = Some(CONTEXT);
    // Keys that type a character or press a focused button must not be stolen.
    let idle = Some("Splitr && !TextInput && !Control");
    let not_typing = Some("Splitr && !TextInput");
    cx.bind_keys([
        KeyBinding::new("ctrl-o", OpenFiles, anywhere),
        KeyBinding::new("ctrl-enter", Start, anywhere),
        KeyBinding::new("space", PlayPause, idle),
        KeyBinding::new("left", SeekBack, not_typing),
        KeyBinding::new("right", SeekForward, not_typing),
        KeyBinding::new("=", ZoomIn, not_typing),
        KeyBinding::new("+", ZoomIn, not_typing),
        KeyBinding::new("-", ZoomOut, not_typing),
        KeyBinding::new("a", Original, not_typing),
        KeyBinding::new("escape", Dismiss, anywhere),
        KeyBinding::new("ctrl-1", ShowSeparate, anywhere),
        KeyBinding::new("ctrl-2", ShowModels, anywhere),
        KeyBinding::new("ctrl-3", ShowJobs, anywhere),
        KeyBinding::new("ctrl-4", ShowSettings, anywhere),
        KeyBinding::new("ctrl-b", ToggleSidebar, anywhere),
        KeyBinding::new("tab", FocusNext, anywhere),
        KeyBinding::new("shift-tab", FocusPrevious, anywhere),
    ]);
}
