//! Keyboard shortcuts: the keys that place windows, and the ones the user gives presets.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayoutList, HKL, HOT_KEY_MODIFIERS, MAPVK_VK_TO_VSC_EX, MOD_ALT, MOD_CONTROL,
    MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, MapVirtualKeyExW, RegisterHotKey, ToUnicodeEx,
    UnregisterHotKey,
};

/// A key and the modifiers held with it. The key is a virtual-key code among those `key_name`
/// knows: letters, digits, numeric keypad digits, F1 to F24 and the arrows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Combo {
    pub win: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub vk: u16,
}

pub const LEFT: u16 = 0x25;
pub const UP: u16 = 0x26;
pub const RIGHT: u16 = 0x27;
pub const DOWN: u16 = 0x28;
const NUMPAD0: u16 = 0x60;
const F1: u16 = 0x70;

/// What a key that places windows does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneKey {
    /// Zone N, from 1.
    Zone(usize),
    /// The zone beside it, by the arrow's virtual-key code.
    Arrow(u16),
}

/// The keys that place windows, with their hotkey ids: Win + Ctrl + Alt with 1 to 9 on the
/// top row (ids 1 to 9) and on the numeric keypad (11 to 19), and the arrows (21 to 24).
pub fn zone_keys() -> Vec<(i32, Combo, ZoneKey)> {
    let combo = |vk| Combo {
        win: true,
        ctrl: true,
        alt: true,
        shift: false,
        vk,
    };
    let mut keys = Vec::new();
    for n in 1..=9u16 {
        keys.push((n as i32, combo(0x30 + n), ZoneKey::Zone(n as usize)));
        keys.push((10 + n as i32, combo(NUMPAD0 + n), ZoneKey::Zone(n as usize)));
    }
    for (i, vk) in [LEFT, UP, RIGHT, DOWN].into_iter().enumerate() {
        keys.push((21 + i as i32, combo(vk), ZoneKey::Arrow(vk)));
    }
    keys
}

/// The bit `zone_keys` id `id` has in a mask of keys: top-row digits first, then the keypad's,
/// then the arrows.
pub fn bit(id: i32) -> u32 {
    match id {
        1..=9 => 1 << (id - 1),
        11..=19 => 1 << (id - 11 + 9),
        _ => 1 << (id - 21 + 18),
    }
}

impl Combo {
    /// Reads how settings.json stores a combination: "Ctrl+Alt+M", "Win+Ctrl+Alt+Num1".
    pub fn parse(text: &str) -> Option<Combo> {
        let mut c = Combo::default();
        let mut parts = text.split('+').map(str::trim).peekable();
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                c.vk = key_code(part)?;
                break;
            }
            match part.to_ascii_lowercase().as_str() {
                "win" => c.win = true,
                "ctrl" => c.ctrl = true,
                "alt" => c.alt = true,
                "shift" => c.shift = true,
                _ => return None,
            }
        }
        (c.vk != 0).then_some(c)
    }

    /// How settings.json stores it.
    pub fn to_setting(self) -> String {
        let mut parts = self.modifier_names(false);
        parts.extend(key_name(self.vk));
        parts.join("+")
    }

    /// How the settings window and the tray menu show it: "Ctrl + Alt + M", "Maj" for Shift in
    /// French, the arrows as ← ↑ → ↓.
    /// Without a key yet, only the modifiers held.
    pub fn label(self, french: bool) -> String {
        let mut parts = self.modifier_names(french);
        parts.extend(key_label(self.vk));
        parts.join(" + ")
    }

    fn modifier_names(self, french: bool) -> Vec<String> {
        let shift = if french { "Maj" } else { "Shift" };
        [
            (self.win, "Win"),
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, shift),
        ]
        .into_iter()
        .filter(|(held, _)| *held)
        .map(|(_, name)| name.to_string())
        .collect()
    }

    pub fn modifiers(self) -> HOT_KEY_MODIFIERS {
        let mut m = MOD_NOREPEAT;
        for (held, flag) in [
            (self.win, MOD_WIN),
            (self.ctrl, MOD_CONTROL),
            (self.alt, MOD_ALT),
            (self.shift, MOD_SHIFT),
        ] {
            if held {
                m |= flag;
            }
        }
        m
    }

    /// One of the keys that place windows.
    pub fn places_windows(self) -> bool {
        zone_keys().iter().any(|(_, c, _)| *c == self)
    }

    /// The character this combination types on one of the installed keyboard layouts, if any:
    /// Windows reads AltGr as Ctrl + Alt, so on AZERTY Ctrl + Alt + 3 types #. A shortcut there
    /// would stop people from typing that character. Only Ctrl + Alt without Win can type one.
    pub fn typed_character(self) -> Option<String> {
        if !(self.ctrl && self.alt) || self.win {
            return None;
        }
        let count = unsafe { GetKeyboardLayoutList(None) }.max(0) as usize;
        let mut layouts = vec![HKL::default(); count];
        let count = unsafe { GetKeyboardLayoutList(Some(&mut layouts)) }.max(0) as usize;
        let mut state = [0u8; 256];
        // Left Ctrl and right Alt: what AltGr sends.
        for vk in [0x11, 0x12, 0xA2, 0xA5] {
            state[vk] = 0x80;
        }
        if self.shift {
            state[0x10] = 0x80;
            state[0xA0] = 0x80;
        }
        layouts[..count].iter().find_map(|&layout| {
            let scan =
                unsafe { MapVirtualKeyExW(self.vk.into(), MAPVK_VK_TO_VSC_EX, Some(layout)) };
            let mut out = [0u16; 8];
            // Flag 4: leave the keyboard state, and any dead key, as they are.
            let n = unsafe { ToUnicodeEx(self.vk.into(), scan, &state, &mut out, 4, Some(layout)) };
            let text = String::from_utf16_lossy(&out[..n.unsigned_abs().min(8) as usize]);
            (n != 0 && text.chars().any(|c| !c.is_control())).then_some(text)
        })
    }

    /// Whether Windows lets this process take the combination right now: another app, or
    /// Windows itself, may already hold it.
    pub fn available(self) -> bool {
        const TRIAL: i32 = 0xBFFF;
        unsafe {
            let ok = RegisterHotKey(None, TRIAL, self.modifiers(), self.vk.into()).is_ok();
            if ok {
                let _ = UnregisterHotKey(None, TRIAL);
            }
            ok
        }
    }
}

fn key_code(name: &str) -> Option<u16> {
    let upper = name.to_ascii_uppercase();
    let b = upper.as_bytes();
    match upper.as_str() {
        "LEFT" => return Some(LEFT),
        "UP" => return Some(UP),
        "RIGHT" => return Some(RIGHT),
        "DOWN" => return Some(DOWN),
        _ => {}
    }
    if b.len() == 1 && (b[0].is_ascii_uppercase() || b[0].is_ascii_digit()) {
        return Some(b[0].into());
    }
    if let Some(n) = upper
        .strip_prefix("NUM")
        .and_then(|n| n.parse::<u16>().ok())
    {
        return (n <= 9).then_some(NUMPAD0 + n);
    }
    let f = upper.strip_prefix('F')?.parse::<u16>().ok()?;
    (1..=24).contains(&f).then_some(F1 + f - 1)
}

/// The name settings.json uses for a key code that `key_code` reads; None for any other key.
fn key_name(vk: u16) -> Option<String> {
    Some(match vk {
        LEFT => "Left".into(),
        UP => "Up".into(),
        RIGHT => "Right".into(),
        DOWN => "Down".into(),
        0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).to_string(),
        0x60..=0x69 => format!("Num{}", vk - NUMPAD0),
        0x70..=0x87 => format!("F{}", vk - F1 + 1),
        _ => return None,
    })
}

fn key_label(vk: u16) -> Option<String> {
    match vk {
        LEFT => Some("←".into()),
        UP => Some("↑".into()),
        RIGHT => Some("→".into()),
        DOWN => Some("↓".into()),
        0x60..=0x69 => Some(format!("Num {}", vk - NUMPAD0)),
        _ => key_name(vk),
    }
}

/// Whether a key can be the key of a shortcut: the keys `key_code` knows.
pub fn known_key(vk: u16) -> bool {
    key_name(vk).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combinations_read_back_as_they_are_written() {
        for text in [
            "Ctrl+Alt+M",
            "Win+Ctrl+Alt+Num1",
            "Alt+Shift+F12",
            "Win+Left",
            "Ctrl+Alt+7",
        ] {
            assert_eq!(Combo::parse(text).unwrap().to_setting(), text);
        }
        let c = Combo::parse(" ctrl + ALT + m ").unwrap();
        assert_eq!(
            (c.ctrl, c.alt, c.win, c.shift, c.vk),
            (true, true, false, false, 0x4D)
        );
        for bad in [
            "",
            "Ctrl+Alt",
            "Ctrl+Alt+Escape",
            "Hyper+M",
            "Ctrl+Alt+F25",
            "Ctrl+Alt+Num10",
        ] {
            assert_eq!(Combo::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn labels_follow_the_language() {
        let c = Combo::parse("Ctrl+Alt+Shift+Num3").unwrap();
        assert_eq!(c.label(false), "Ctrl + Alt + Shift + Num 3");
        assert_eq!(c.label(true), "Ctrl + Alt + Maj + Num 3");
        assert_eq!(
            Combo::parse("Win+Ctrl+Alt+Left").unwrap().label(false),
            "Win + Ctrl + Alt + ←"
        );
        let held = Combo {
            ctrl: true,
            alt: true,
            ..Default::default()
        };
        assert_eq!(
            held.label(false),
            "Ctrl + Alt",
            "the modifiers held, before the key"
        );
        for vk in [0x0D, 0x20, 0x08, 0x2E, 0xBA, 0x6A] {
            assert!(!known_key(vk), "{vk:#x}");
        }
        assert!(known_key(0x87) && !known_key(0x88), "F24 is the last");
    }

    #[test]
    fn the_keys_that_place_windows_are_reserved() {
        let keys = zone_keys();
        assert_eq!(keys.len(), 22);
        let bits: u32 = keys.iter().map(|(id, _, _)| bit(*id)).fold(0, |a, b| a | b);
        assert_eq!(bits, (1 << 22) - 1, "one bit each");
        assert!(Combo::parse("Win+Ctrl+Alt+3").unwrap().places_windows());
        assert!(Combo::parse("Win+Ctrl+Alt+Num9").unwrap().places_windows());
        assert!(Combo::parse("Win+Ctrl+Alt+Down").unwrap().places_windows());
        assert!(
            !Combo::parse("Win+Ctrl+Alt+Shift+3")
                .unwrap()
                .places_windows()
        );
        assert!(!Combo::parse("Ctrl+Alt+3").unwrap().places_windows());
        assert!(keys.iter().all(|(_, c, _)| known_key(c.vk)));
    }

    #[test]
    fn only_ctrl_alt_without_win_can_type_a_character() {
        // Whatever the installed layouts: Win, or no Alt, never types.
        assert_eq!(
            Combo::parse("Win+Ctrl+Alt+3").unwrap().typed_character(),
            None
        );
        assert_eq!(
            Combo::parse("Ctrl+Shift+3").unwrap().typed_character(),
            None
        );
        // No layout types a character with Ctrl + Alt + F5.
        assert_eq!(Combo::parse("Ctrl+Alt+F5").unwrap().typed_character(), None);
    }
}
