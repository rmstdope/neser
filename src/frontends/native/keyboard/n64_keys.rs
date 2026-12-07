//! The Nintendo 64's default keyboard: which key presses which controller button, and the
//! notices F5, F6 and F7 show instead of acting.

use crate::n64::console::button_id::*;
use winit::keyboard::KeyCode;

/// The default keys, one per controller input. The analog stick keys move it all the way.
const KEYS: [(KeyCode, u8); 18] = [
    (KeyCode::KeyW, STICK_UP),
    (KeyCode::KeyS, STICK_DOWN),
    (KeyCode::KeyA, STICK_LEFT),
    (KeyCode::KeyD, STICK_RIGHT),
    (KeyCode::ArrowUp, D_UP),
    (KeyCode::ArrowDown, D_DOWN),
    (KeyCode::ArrowLeft, D_LEFT),
    (KeyCode::ArrowRight, D_RIGHT),
    (KeyCode::KeyT, A),
    (KeyCode::KeyR, B),
    (KeyCode::KeyI, C_UP),
    (KeyCode::KeyJ, C_LEFT),
    (KeyCode::KeyK, C_DOWN),
    (KeyCode::KeyL, C_RIGHT),
    (KeyCode::KeyQ, Z),
    (KeyCode::Digit1, L),
    (KeyCode::KeyE, R),
    (KeyCode::Digit5, START),
];

/// The controller button (or stick direction) id `key_code` presses on a Nintendo 64.
pub(super) fn button_id(key_code: KeyCode) -> Option<u8> {
    KEYS.iter()
        .find(|&&(key, _)| key == key_code)
        .map(|&(_, id)| id)
}

/// The notice `key_code` shows on a Nintendo 64 instead of acting, if it is one of the three
/// keys that do.
pub(super) fn notice(key_code: KeyCode) -> Option<&'static str> {
    match key_code {
        KeyCode::F5 => Some("The debugger isn't available for the N64 yet."),
        KeyCode::F6 | KeyCode::F7 => Some("Save states aren't available for the N64 yet."),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_default_key_presses_its_controller_input() {
        let rows = [
            (KeyCode::KeyW, STICK_UP),
            (KeyCode::KeyA, STICK_LEFT),
            (KeyCode::KeyS, STICK_DOWN),
            (KeyCode::KeyD, STICK_RIGHT),
            (KeyCode::ArrowUp, D_UP),
            (KeyCode::ArrowDown, D_DOWN),
            (KeyCode::ArrowLeft, D_LEFT),
            (KeyCode::ArrowRight, D_RIGHT),
            (KeyCode::KeyT, A),
            (KeyCode::KeyR, B),
            (KeyCode::KeyI, C_UP),
            (KeyCode::KeyJ, C_LEFT),
            (KeyCode::KeyK, C_DOWN),
            (KeyCode::KeyL, C_RIGHT),
            (KeyCode::KeyQ, Z),
            (KeyCode::Digit1, L),
            (KeyCode::KeyE, R),
            (KeyCode::Digit5, START),
        ];
        for (key, id) in rows {
            assert_eq!(button_id(key), Some(id), "{key:?}");
        }
    }

    #[test]
    fn no_two_keys_press_the_same_input_and_other_keys_press_nothing() {
        let mut ids: Vec<u8> = KEYS.iter().map(|&(_, id)| id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), KEYS.len());
        assert_eq!(button_id(KeyCode::KeyH), None);
        assert_eq!(button_id(KeyCode::Space), None);
    }

    #[test]
    fn f5_f6_f7_have_the_families_notices_and_other_keys_none() {
        assert_eq!(
            notice(KeyCode::F5),
            Some("The debugger isn't available for the N64 yet.")
        );
        let saves = Some("Save states aren't available for the N64 yet.");
        assert_eq!(notice(KeyCode::F6), saves);
        assert_eq!(notice(KeyCode::F7), saves);
        assert_eq!(notice(KeyCode::F8), None);
        assert_eq!(notice(KeyCode::F1), None);
    }
}
