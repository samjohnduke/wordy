//! How keyboard shortcuts are written, read from the key bindings themselves.

use gpui_kit::*;

const JOIN: &str = if cfg!(target_os = "macos") { "" } else { "+" };

/// The shortcut for `action` as this platform writes it, or nothing when it
/// has none.
pub fn shortcut(action: &dyn Action, cx: &App) -> String {
    shortcuts(&[action], cx)
}

/// The shortcuts for related actions, such as "⌘1 / 2 / 3". One with the same
/// modifiers as the one before it shows only its key.
pub fn shortcuts(actions: &[&dyn Action], cx: &App) -> String {
    describe(actions, &cx.key_bindings().borrow())
}

/// `label` with the shortcut for `action` after it, for a tooltip.
pub fn with_shortcut(label: &str, action: &dyn Action, cx: &App) -> String {
    match shortcut(action, cx) {
        keys if keys.is_empty() => label.to_string(),
        keys => format!("{label} ({keys})"),
    }
}

fn describe(actions: &[&dyn Action], keymap: &Keymap) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut last = Modifiers::default();
    for k in actions.iter().filter_map(|a| keystroke(*a, keymap)) {
        out.push(if !out.is_empty() && k.modifiers == last {
            key_name(&k.key)
        } else {
            pretty(&k)
        });
        last = k.modifiers;
    }
    out.join(" / ")
}

/// The keystroke to show for `action`. Some have both a Cmd and a Ctrl
/// binding, so the platform's own comes first.
fn keystroke(action: &dyn Action, keymap: &Keymap) -> Option<Keystroke> {
    let all: Vec<&Keystroke> = keymap
        .bindings_for_action(action)
        .filter_map(|b| b.keystrokes().first())
        .map(|k| k.inner())
        .collect();
    let native = all.iter().find(|k| k.modifiers.secondary());
    native.or(all.first()).map(|k| (*k).clone())
}

fn pretty(k: &Keystroke) -> String {
    let mac = cfg!(target_os = "macos");
    let m = &k.modifiers;
    let mut parts: Vec<String> = Vec::new();
    if m.control {
        parts.push(if mac { "⌃" } else { "Ctrl" }.into());
    }
    if m.alt {
        parts.push(if mac { "⌥" } else { "Alt" }.into());
    }
    if m.shift {
        parts.push(if mac { "⇧" } else { "Shift" }.into());
    }
    if m.platform {
        parts.push(if mac { "⌘" } else { "Super" }.into());
    }
    parts.push(key_name(&k.key));
    parts.join(JOIN)
}

fn key_name(key: &str) -> String {
    match key {
        "enter" => "Enter".into(),
        "escape" => "Esc".into(),
        "tab" => "Tab".into(),
        "space" => "Space".into(),
        "backspace" => "⌫".into(),
        "delete" => "Del".into(),
        "up" => "↑".into(),
        "down" => "↓".into(),
        "left" => "←".into(),
        "right" => "→".into(),
        key if key.chars().count() == 1 => key.to_uppercase(),
        key => key.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{describe, Action, KeyBinding, Keymap};
    use crate::app::{Find, Replace, Save, SpaceManuscript, SpaceNotes, SpaceWorld, ToggleTheme};

    fn keymap() -> Keymap {
        Keymap::new(vec![
            KeyBinding::new("cmd-s", Save, None),
            KeyBinding::new("ctrl-s", Save, None),
            KeyBinding::new("secondary-1", SpaceManuscript, None),
            KeyBinding::new("secondary-2", SpaceWorld, None),
            KeyBinding::new("secondary-3", SpaceNotes, None),
            KeyBinding::new("secondary-f", Find, None),
            KeyBinding::new("secondary-alt-f", Replace, None),
        ])
    }

    #[test]
    fn shortcuts_use_the_platforms_own_keys() {
        let mac = cfg!(target_os = "macos");
        let shown = |actions: &[&dyn Action]| describe(actions, &keymap());
        assert_eq!(shown(&[&Save]), if mac { "⌘S" } else { "Ctrl+S" });
        assert_eq!(
            shown(&[&Find, &Replace]),
            if mac { "⌘F / ⌥⌘F" } else { "Ctrl+F / Ctrl+Alt+F" }
        );
        assert_eq!(shown(&[&ToggleTheme]), "");
    }

    #[test]
    fn related_shortcuts_write_their_modifiers_once() {
        let mac = cfg!(target_os = "macos");
        assert_eq!(
            describe(&[&SpaceManuscript, &SpaceWorld, &SpaceNotes], &keymap()),
            if mac { "⌘1 / 2 / 3" } else { "Ctrl+1 / 2 / 3" }
        );
    }
}
