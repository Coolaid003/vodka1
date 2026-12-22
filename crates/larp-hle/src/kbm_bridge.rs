//! The bridge between the Native K&M fork's input modules (`nativekbm`,
//! `keymap`, `keymapscreen`, `lastinput`, `prompticons`...: ported as they
//! are) and Vodka's own mouse and keyboard (`gameinput::mnk`, `mouselook`,
//! `gameinput::menumouse`).
//!
//! In the fork those modules asked upstream larpcity's mouse layer
//! (`gameinput::mouse`, `mapmouse`, `mousehook`) a few questions. Vodka has
//! none of that layer; it has its own, which stays: its 1:1 mouse look,
//! its mouse on the menus and the map, its capture of the cursor. The
//! modules keep their paths (`crate::modules::gameinput::mouse`,
//! `crate::mapmouse`, `crate::mousehook`, thin modules that call here) so
//! that they stay the fork's files, byte for byte.
//!
//! Who has what, with the native keyboard on:
//! - The keys: the title's own keyboard+mouse device (`nativekbm`), by
//!   action (`keymap`); Vodka's stand-in pad presses nothing for a key but
//!   the left stick's (`gameinput::mnk::sample`), as the fork's pad did.
//! - The mouse in the world: the device's buttons and wheel, by action;
//!   the look stays Vodka's (`mouselook`), the fork's mouse look
//!   (`nativelook`) stays off (its gate needs Vodka's camera off).
//! - The mouse on the title's menus and map: Vodka's (`menumouse`); the
//!   device sends no button, wheel or cursor there ([`mouse_on_vodka_ui`]),
//!   so no click or notch counts twice.

use crate::modules::gameinput::menumouse::UiMode;

/// The mouse is held by Vodka's look (hidden, kept in the window, its
/// counts taken): the fork's `mouse_captured`.
pub fn mouse_captured() -> bool {
    crate::mouselook::captured()
}

/// The mouse is Vodka's menus' or map's now (`menumouse`): what the fork
/// asked as "the map has the mouse" (`mapmouse::is_map_active`), where the
/// device kept the mouse's own values from the title. Vodka's menus take
/// the clicks and the wheel (A, B, the d-pad), so the device must not.
pub fn mouse_on_vodka_ui() -> bool {
    crate::mouselook::ui_mode() != UiMode::None
}

/// The title's map is open (Vodka's map hooks).
pub fn map_open() -> bool {
    crate::mouselook::map_active()
}

/// The F10 menu has the input.
pub fn f10_open() -> bool {
    crate::modules::gameinput::f10_open()
}

/// Vodka's 1:1 mouse look is placed or will be (`bindings.ini` on, its
/// `NativeAim` not off): the fork's direct camera, which keeps the fork's
/// own mouse look (`LARP_NATIVE_MOUSE_LOOK`) off, as two looks on one
/// camera would turn it twice.
pub fn vodka_look() -> bool {
    crate::mouselook::installed() || crate::modules::gameinput::aim_settings().is_some_and(|aim| aim.native)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_fork_paths_answer_from_here() {
        // No hook placed in a test: nothing is captured, no menu or map is open.
        assert!(!super::mouse_captured());
        assert!(!super::mouse_on_vodka_ui());
        assert!(!crate::mapmouse::is_map_active());
        assert!(!crate::mapmouse::is_map_open_now());
    }
}
