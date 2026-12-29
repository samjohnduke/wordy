//! Shared by `tests/themes.rs` and the unit tests in `src/prefs.rs`.

use gpui_kit::component::ThemeColor;
use gpui_kit::*;

/// The WCAG AA minimum for text below 18pt.
const SMALL_TEXT: f32 = 4.5;

fn luminance(color: Hsla) -> f32 {
    let c = color.to_rgb();
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
}

fn ratio(a: Hsla, b: Hsla) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Checks small text on the backgrounds the app puts it on, taking the
/// window's own background as opaque.
pub fn assert_small_text_is_readable(name: &str, t: &ThemeColor) {
    let panel = t.background.blend(t.secondary.opacity(0.4));
    let still = [
        ("background", t.background),
        ("panel", panel),
        ("sidebar", t.sidebar),
        ("status bar", t.status_bar),
        ("popover", t.popover),
    ];
    let hovered = [
        ("tab bar", t.tab_bar),
        ("title bar", t.title_bar),
        ("hovered row", t.secondary),
        ("selected row", t.accent),
    ];
    let check = |what: &str, color: Hsla, on: &[(&str, Hsla)]| {
        for (place, background) in on {
            let r = ratio(color, *background);
            assert!(r >= SMALL_TEXT, "{name}: {what} on {place} is {r:.2}:1");
        }
    };
    check("secondary text", t.muted_foreground, &still);
    check("secondary text", t.muted_foreground, &hovered);
    check("error text", t.danger, &still);
    check("accent text", t.primary, &still);
    check("link", t.link, &still[..1]);
    check("button label", t.primary_foreground, &[("primary button", t.primary)]);
}
