//! The Nintendo 64's default keyboard: which key presses which controller button, and the
//! notice F5 shows instead of acting.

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

/// What F5 shows on a Nintendo 64 instead of opening the debugger.
pub(super) const DEBUGGER_NOTICE: &str = "The debugger isn't available for the N64 yet.";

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

    /// The desktop's keys and the shared table (which the web reads) are the same keys.
    #[test]
    fn the_desktop_keys_are_the_shared_tables_n64_rows() {
        use crate::platform::emulator::SystemType;
        use crate::platform::key_bindings::{Input, Shell, bindings_of};
        let rows: Vec<_> = bindings_of(Shell::Desktop)
            .filter(|b| b.console == SystemType::N64)
            .map(|b| {
                let Input::N64Pad(button) = b.input else {
                    panic!("{b:?}")
                };
                (b.key, button.id())
            })
            .collect();
        assert_eq!(rows.len(), KEYS.len());
        for (key, id) in rows {
            let winit = crate::frontends::native::keyboard::controller_mapping::winit_key(key);
            assert_eq!(button_id(winit), Some(id), "{key:?}");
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
}
