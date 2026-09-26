//! Canonical key-name <-> virtual-key table, shared by `keyboard_manager.rs`
//! (which reads/writes `"Ctrl+Shift+K"`-style chord strings to the
//! preferences database) and `main.rs` (which needs to turn those same
//! strings into real `ACCEL` entries for `CreateAcceleratorTableW`).
//!
//! Real gap this closes: `dialogs::keyboard_manager`'s `FEATURE_REGISTRY`
//! stores default chords, and its dialog lets you view/edit/save per-profile
//! overrides - but until this module existed, nothing in `scanmaster-app`
//! ever turned any of those saved strings back into a live keyboard
//! shortcut. The live accelerator table was a completely separate, static,
//! hardcoded list (`main.rs`'s old `accelerator_specs()`). Rebinding a
//! shortcut in the dialog updated the database and the dialog's own display
//! and nothing else.
//!
//! One table, used in both directions, is essential: `key_capture.rs`'s
//! captured-chord formatting and this module's parsing MUST agree on names,
//! or a chord the user just set would immediately fail to parse back into a
//! real key. Names here match the registry's own existing default-chord
//! strings (`"Ctrl+Alt+D1"`, `"Ctrl+OemPlus"`, `"Alt+PageUp"`, ...) - the
//! same naming convention C#'s `Input/KeyboardManager.cs` uses for its WPF
//! `Key` enum names, ported directly rather than reinvented.

use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// (canonical name, virtual-key code). Order doesn't matter for lookup;
/// kept roughly grouped for readability.
const VK_NAMES: &[(&str, u16)] = &[
    ("D0", b'0' as u16), ("D1", b'1' as u16), ("D2", b'2' as u16), ("D3", b'3' as u16),
    ("D4", b'4' as u16), ("D5", b'5' as u16), ("D6", b'6' as u16), ("D7", b'7' as u16),
    ("D8", b'8' as u16), ("D9", b'9' as u16),
    ("F1", VK_F1.0), ("F2", VK_F2.0), ("F3", VK_F3.0), ("F4", VK_F4.0),
    ("F5", VK_F5.0), ("F6", VK_F6.0), ("F7", VK_F7.0), ("F8", VK_F8.0),
    ("F9", VK_F9.0), ("F10", VK_F10.0), ("F11", VK_F11.0), ("F12", VK_F12.0),
    ("F13", VK_F13.0), ("F14", VK_F14.0), ("F15", VK_F15.0), ("F16", VK_F16.0),
    ("F17", VK_F17.0), ("F18", VK_F18.0), ("F19", VK_F19.0), ("F20", VK_F20.0),
    ("F21", VK_F21.0), ("F22", VK_F22.0), ("F23", VK_F23.0), ("F24", VK_F24.0),
    ("Left", VK_LEFT.0), ("Right", VK_RIGHT.0), ("Up", VK_UP.0), ("Down", VK_DOWN.0),
    ("PageUp", VK_PRIOR.0), ("PageDown", VK_NEXT.0), ("Home", VK_HOME.0), ("End", VK_END.0),
    ("Insert", VK_INSERT.0), ("Delete", VK_DELETE.0), ("Back", VK_BACK.0),
    ("Tab", VK_TAB.0), ("Return", VK_RETURN.0), ("Escape", VK_ESCAPE.0), ("Space", VK_SPACE.0),
    ("OemPlus", VK_OEM_PLUS.0), ("OemMinus", VK_OEM_MINUS.0),
    ("OemComma", VK_OEM_COMMA.0), ("OemPeriod", VK_OEM_PERIOD.0),
    ("OemQuestion", VK_OEM_2.0), ("OemSemicolon", VK_OEM_1.0), ("OemQuotes", VK_OEM_7.0),
    ("OemOpenBrackets", VK_OEM_4.0), ("OemCloseBrackets", VK_OEM_6.0),
    ("OemPipe", VK_OEM_5.0), ("OemTilde", VK_OEM_3.0), ("OemBackslash", VK_OEM_102.0),
    ("NumPad0", VK_NUMPAD0.0), ("NumPad1", VK_NUMPAD1.0), ("NumPad2", VK_NUMPAD2.0), ("NumPad3", VK_NUMPAD3.0),
    ("NumPad4", VK_NUMPAD4.0), ("NumPad5", VK_NUMPAD5.0), ("NumPad6", VK_NUMPAD6.0), ("NumPad7", VK_NUMPAD7.0),
    ("NumPad8", VK_NUMPAD8.0), ("NumPad9", VK_NUMPAD9.0),
    ("Add", VK_ADD.0), ("Subtract", VK_SUBTRACT.0), ("Multiply", VK_MULTIPLY.0), ("Divide", VK_DIVIDE.0),
    ("Decimal", VK_DECIMAL.0), ("Pause", VK_PAUSE.0), ("Scroll", VK_SCROLL.0), ("Apps", VK_APPS.0),
];

/// How a key reads in menus and the Keyboard Manager: the character it
/// types or its usual short name ("Ctrl+=" rather than "Ctrl+OemPlus").
const DISPLAY_NAMES: &[(&str, &str)] = &[
    ("OemPlus", "="), ("OemMinus", "-"), ("OemComma", ","), ("OemPeriod", "."), ("OemQuestion", "/"),
    ("OemSemicolon", ";"), ("OemQuotes", "'"), ("OemOpenBrackets", "["), ("OemCloseBrackets", "]"),
    ("OemPipe", "\\"), ("OemTilde", "`"), ("OemBackslash", "\\ (102)"),
    ("PageUp", "PgUp"), ("PageDown", "PgDn"), ("Return", "Enter"), ("Back", "Backspace"), ("Escape", "Esc"),
    ("Delete", "Del"), ("Insert", "Ins"), ("Add", "Num +"), ("Subtract", "Num -"), ("Multiply", "Num *"),
    ("Divide", "Num /"), ("Decimal", "Num ."), ("Scroll", "Scroll Lock"), ("Apps", "Menu key"),
];

/// Letters A-Z are handled programmatically (VK code == ASCII code), not
/// listed in `VK_NAMES`, to avoid 26 redundant table rows.
fn name_to_vk(name: &str) -> Option<u16> {
    if name.len() == 1 {
        let c = name.chars().next().unwrap();
        if c.is_ascii_alphabetic() {
            return Some(c.to_ascii_uppercase() as u16);
        }
    }
    if let Some(vk) = VK_NAMES.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, vk)| *vk) {
        return Some(vk);
    }
    // Any other key is stored by its code ("Key0xE2"), so it still works.
    name.strip_prefix("Key0x").and_then(|hex| u16::from_str_radix(hex, 16).ok()).filter(|vk| *vk > 0 && *vk < 0xFF)
}

fn vk_to_name(vk: u16) -> Option<String> {
    if (b'A' as u16..=b'Z' as u16).contains(&vk) {
        return Some((vk as u8 as char).to_string());
    }
    VK_NAMES.iter().find(|(_, v)| *v == vk).map(|(n, _)| n.to_string()).or_else(|| (vk > 0 && vk < 0xFF).then(|| format!("Key0x{vk:02X}")))
}

/// The chord as people read it: `"Ctrl+OemPlus"` -> `"Ctrl+="`,
/// `"Ctrl+Alt+D1"` -> `"Ctrl+Alt+1"`, `"Ctrl+PageDown"` -> `"Ctrl+PgDn"`.
pub(crate) fn display_chord(chord: &str) -> String {
    chord
        .split('+')
        .map(|part| {
            if let Some(d) = part.strip_prefix('D').filter(|d| d.len() == 1 && d.as_bytes()[0].is_ascii_digit()) {
                return d.to_string();
            }
            if let Some(n) = part.strip_prefix("NumPad").filter(|d| d.len() == 1) {
                return format!("Num {n}");
            }
            DISPLAY_NAMES.iter().find(|(n, _)| *n == part).map_or_else(|| part.to_string(), |(_, d)| (*d).to_string())
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// Parses a `"Ctrl+Shift+K"`-style chord (as stored by `keyboard_manager.rs`
/// / produced by `key_capture::capture_chord`) into `(ctrl, shift, alt, vk)`.
/// Returns `None` for an empty string or an unrecognized key name (fails
/// closed - an unparseable saved chord is simply not registered as a live
/// shortcut, rather than panicking or guessing).
pub(crate) fn parse_chord(chord: &str) -> Option<(bool, bool, bool, u16)> {
    if chord.trim().is_empty() {
        return None;
    }
    let mut ctrl = false;
    let mut shift = false;
    let mut alt = false;
    let mut key_part = None;
    for part in chord.split('+') {
        match part {
            "Ctrl" => ctrl = true,
            "Shift" => shift = true,
            "Alt" => alt = true,
            other => key_part = Some(other),
        }
    }
    let vk = name_to_vk(key_part?)?;
    Some((ctrl, shift, alt, vk))
}

/// Inverse of `parse_chord` - builds the canonical display string for a
/// given modifier/vk combination, e.g. for `key_capture.rs` to format a
/// just-captured keystroke in the SAME naming convention `parse_chord` (and
/// the registry's own default-chord strings) expect. Returns `None` for a
/// virtual key with no canonical name (the caller falls back to raw
/// `GetKeyNameTextW` text in that case - still usable, just less pretty).
pub(crate) fn format_chord(ctrl: bool, shift: bool, alt: bool, vk: u16) -> Option<String> {
    let mut parts = Vec::new();
    if ctrl { parts.push("Ctrl".to_string()); }
    if shift { parts.push("Shift".to_string()); }
    if alt { parts.push("Alt".to_string()); }
    parts.push(vk_to_name(vk)?);
    Some(parts.join("+"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_every_registry_default_chord_shape() {
        // Representative sample covering every distinct name class this
        // module has to handle - a stronger check than testing every one
        // of FEATURE_REGISTRY's ~194 entries here would be (that
        // exhaustive check lives in keyboard_manager.rs's own tests via
        // parse_chord directly), but the round-trip property is what
        // actually matters for correctness.
        for chord in [
            "Ctrl+N", "F12", "Alt+PageUp", "Ctrl+Alt+D1", "Ctrl+OemPlus",
            "Ctrl+Shift+OemTilde", "Alt+Left", "Ctrl+Alt+OemCloseBrackets",
            "Shift+F3", "Ctrl+D0", "Z",
        ] {
            let (ctrl, shift, alt, vk) = parse_chord(chord).unwrap_or_else(|| panic!("{chord} failed to parse"));
            let formatted = format_chord(ctrl, shift, alt, vk).unwrap_or_else(|| panic!("{chord} failed to reformat"));
            assert_eq!(formatted, chord, "round-trip mismatch for {chord}");
        }
    }

    #[test]
    fn unnamed_keys_round_trip_by_code_and_display_is_readable() {
        let chord = format_chord(true, false, false, 0xE2).unwrap();
        assert_eq!(parse_chord(&chord), Some((true, false, false, 0xE2)));
        assert_eq!(display_chord("Ctrl+OemPlus"), "Ctrl+=");
        assert_eq!(display_chord("Ctrl+Alt+D1"), "Ctrl+Alt+1");
        assert_eq!(display_chord("Ctrl+Shift+OemTilde"), "Ctrl+Shift+`");
        assert_eq!(display_chord("Alt+PageDown"), "Alt+PgDn");
        assert_eq!(display_chord("Ctrl+Add"), "Ctrl+Num +");
        assert_eq!(display_chord("F12"), "F12");
        assert_eq!(display_chord("Ctrl+D"), "Ctrl+D");
    }

    #[test]
    fn empty_chord_parses_to_none() {
        assert!(parse_chord("").is_none());
        assert!(parse_chord("   ").is_none());
    }

    #[test]
    fn garbage_key_name_parses_to_none_not_a_panic() {
        assert!(parse_chord("Ctrl+NotAKey").is_none());
    }
}
