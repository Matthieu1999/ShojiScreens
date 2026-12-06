//! Records a keyboard shortcut in the settings window. Slint tells neither the numeric keypad
//! from the top row nor AltGr from Ctrl + Alt, so a keyboard hook reads the keys' codes. It is
//! the window thread's own hook, which sees only the keys sent to this window, and only while
//! recording. Meanwhile the background app lets go of its keyboard shortcuts, so that they reach
//! the window too.

use std::cell::RefCell;
use std::rc::Rc;

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_CAPITAL, VK_CONTROL, VK_ESCAPE, VK_INSERT, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HC_ACTION, HHOOK, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD,
};

use crate::hotkeys::Combo;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// The modifiers held now, with no key yet.
    Held(Combo),
    /// A key, with the modifiers held.
    Pressed(Combo),
    /// Escape.
    Cancelled,
    /// Tab: recording stops, and the focus moves on as usual.
    Tabbed,
}

/// What the hook knows of the keyboard.
#[derive(Default)]
struct Keys {
    /// Keys whose press the hook kept from the window: their release is kept too.
    held: Vec<u32>,
    /// Modifiers down, by virtual-key code, including those already down when recording began.
    down: Vec<u32>,
}

/// What the window does with each event.
type OnEvent = Rc<dyn Fn(Event)>;

thread_local! {
    static HOOK: RefCell<Option<HHOOK>> = const { RefCell::new(None) };
    static KEYS: RefCell<Keys> = RefCell::new(Keys::default());
    static ON_EVENT: RefCell<Option<OnEvent>> = const { RefCell::new(None) };
}

const SHIFT: u32 = VK_SHIFT.0 as u32;
const CTRL: u32 = VK_CONTROL.0 as u32;
const ALT: u32 = VK_MENU.0 as u32;
const LWIN: u32 = VK_LWIN.0 as u32;
const RWIN: u32 = VK_RWIN.0 as u32;
/// The modifiers as the window's messages give them: AltGr comes as Ctrl then Alt.
const MODIFIERS: [u32; 5] = [SHIFT, CTRL, ALT, LWIN, RWIN];
/// CapsLock and Insert: Narrator's key.
const NARRATOR: [u32; 2] = [VK_CAPITAL.0 as u32, VK_INSERT.0 as u32];

/// Starts recording on the window's thread, unless already recording. `on_event` runs there.
pub fn start(on_event: impl Fn(Event) + 'static) -> bool {
    if HOOK.with_borrow(Option::is_some) {
        return false;
    }
    let thread = unsafe { GetCurrentThreadId() };
    let Ok(hook) = (unsafe { SetWindowsHookExW(WH_KEYBOARD, Some(proc), None, thread) }) else {
        return false;
    };
    HOOK.with_borrow_mut(|h| *h = Some(hook));
    KEYS.with_borrow_mut(|k| {
        *k = Keys {
            held: Vec::new(),
            down: MODIFIERS
                .into_iter()
                .filter(|&vk| unsafe { GetKeyState(vk as i32) } < 0)
                .collect(),
        }
    });
    ON_EVENT.with_borrow_mut(|e| *e = Some(Rc::new(on_event)));
    true
}

/// Stops recording.
pub fn finish() {
    ON_EVENT.with_borrow_mut(|e| *e = None);
    if let Some(hook) = HOOK.with_borrow_mut(Option::take) {
        unsafe {
            let _ = UnhookWindowsHookEx(hook);
        }
    }
}

fn modifiers(down: &[u32]) -> Combo {
    let any = |keys: &[u32]| keys.iter().any(|k| down.contains(k));
    Combo {
        win: any(&[LWIN, RWIN]),
        shift: any(&[SHIFT]),
        ctrl: any(&[CTRL]),
        alt: any(&[ALT]),
        vk: 0,
    }
}

impl Keys {
    /// Reads a key press or release. Returns whether to keep it from the window's controls, and
    /// what to tell the window. `narrator` says Narrator's key is held: what goes with it is
    /// Narrator's.
    fn key(&mut self, vk: u32, pressed: bool, narrator: bool) -> (bool, Option<Event>) {
        let modifier = MODIFIERS.contains(&vk);
        if !pressed {
            if modifier {
                self.down.retain(|&k| k != vk);
            }
            let kept = self.held.iter().position(|&k| k == vk);
            if let Some(i) = kept {
                self.held.remove(i);
            }
            let event = modifier.then(|| Event::Held(modifiers(&self.down)));
            return (kept.is_some(), event);
        }
        if narrator || NARRATOR.contains(&vk) {
            return (false, None);
        }
        if modifier {
            let repeat = self.down.contains(&vk);
            if !repeat {
                self.down.push(vk);
            }
            // Shift, Ctrl and Win do nothing alone, and Shift + Tab must reach the window. Alt
            // is kept: released alone, it would open the window's menu.
            let keep = vk == ALT;
            if keep && !self.held.contains(&vk) {
                self.held.push(vk);
            }
            return (keep, (!repeat).then(|| Event::Held(modifiers(&self.down))));
        }
        let held = modifiers(&self.down);
        // Tab and Shift + Tab move the focus on, as usual.
        if vk == u32::from(VK_TAB.0) && !held.ctrl && !held.alt && !held.win {
            return (false, Some(Event::Tabbed));
        }
        if self.held.contains(&vk) {
            return (true, None);
        }
        self.held.push(vk);
        let event = if vk == u32::from(VK_ESCAPE.0) {
            Event::Cancelled
        } else {
            Event::Pressed(Combo {
                vk: vk as u16,
                ..held
            })
        };
        (true, Some(event))
    }
}

/// Hands the event over once the hook has returned: posted, so that it wakes the event loop.
fn deliver(event: Event) {
    let _ = slint::invoke_from_event_loop(move || {
        let on_event = ON_EVENT.with_borrow(Clone::clone);
        if let Some(on_event) = on_event {
            on_event(event);
        }
    });
}

unsafe extern "system" fn proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // HC_ACTION: a key message taken from the queue, once. The virtual-key code is in wparam,
    // and bit 31 of lparam says whether the key is released.
    if code == HC_ACTION as i32 {
        let pressed = lparam.0 & (1 << 31) == 0;
        let narrator = NARRATOR
            .iter()
            .any(|&k| unsafe { GetKeyState(k as i32) } < 0);
        let (keep, event) = KEYS.with_borrow_mut(|k| k.key(wparam.0 as u32, pressed, narrator));
        if let Some(event) = event {
            deliver(event);
        }
        if keep {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ESCAPE: u32 = 0x1B;
    const TAB: u32 = 0x09;

    fn combo(ctrl: bool, alt: bool, shift: bool, vk: u16) -> Combo {
        Combo {
            ctrl,
            alt,
            shift,
            vk,
            ..Default::default()
        }
    }

    #[test]
    fn a_shortcut_is_read_and_its_keys_kept_from_the_window() {
        let mut k = Keys::default();
        let ctrl = combo(true, false, false, 0);
        let ctrl_alt = combo(true, true, false, 0);
        assert_eq!(
            k.key(CTRL, true, false),
            (false, Some(Event::Held(ctrl))),
            "Ctrl does nothing alone"
        );
        assert_eq!(
            k.key(ALT, true, false),
            (true, Some(Event::Held(ctrl_alt))),
            "Alt alone opens the menu"
        );
        assert_eq!(k.key(ALT, true, false), (true, None), "auto-repeat");
        assert_eq!(
            k.key(0x4D, true, false),
            (true, Some(Event::Pressed(combo(true, true, false, 0x4D))))
        );
        assert_eq!(k.key(0x4D, true, false), (true, None), "auto-repeat");
        assert_eq!(k.key(0x4D, false, false), (true, None));
        assert_eq!(k.key(ALT, false, false), (true, Some(Event::Held(ctrl))));
        assert_eq!(
            k.key(CTRL, false, false),
            (false, Some(Event::Held(Combo::default())))
        );
        assert!(k.held.is_empty() && k.down.is_empty());
    }

    #[test]
    fn altgr_reads_as_ctrl_alt() {
        // AltGr comes as Ctrl, then Alt.
        let mut k = Keys::default();
        k.key(CTRL, true, false);
        k.key(ALT, true, false);
        let (_, e) = k.key(0x33, true, false);
        assert_eq!(e, Some(Event::Pressed(combo(true, true, false, 0x33))));
    }

    #[test]
    fn escape_cancels_tab_moves_on_and_narrator_keeps_its_keys() {
        let mut k = Keys::default();
        assert_eq!(k.key(ESCAPE, true, false), (true, Some(Event::Cancelled)));
        let mut k = Keys::default();
        assert_eq!(k.key(TAB, true, false), (false, Some(Event::Tabbed)));
        // Shift + Tab goes back: Shift reaches the window, and so does Tab.
        let mut k = Keys::default();
        assert!(!k.key(SHIFT, true, false).0);
        assert_eq!(k.key(TAB, true, false), (false, Some(Event::Tabbed)));
        let mut k = Keys::default();
        assert_eq!(k.key(0x14, true, false), (false, None), "CapsLock");
        assert_eq!(
            k.key(0x4D, true, true),
            (false, None),
            "with Narrator's key held"
        );
        // A release the hook never kept goes through.
        assert_eq!(k.key(0x4D, false, false), (false, None));
    }
}
