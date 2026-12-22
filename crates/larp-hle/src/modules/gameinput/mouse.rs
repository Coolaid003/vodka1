//! What the Native K&M fork's input modules asked upstream larpcity's mouse
//! and keyboard layer, answered by Vodka's (`crate::kbm_bridge`): the path
//! they ask by, so that they stay the fork's files.

/// Upstream's Input mode. Vodka's Auto, Keys, Xbox and PlayStation are the
/// prompts' styles; its keyboard and mouse is off only without
/// `bindings.ini` (or `LARP_MNK=0`): that reads as Gamepad here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlsMode {
    Auto,
    Mnk,
    Pad,
}

/// The Input mode: [`ControlsMode::Pad`] with Vodka's keyboard and mouse
/// off, else [`ControlsMode::Auto`] (see the type).
pub fn controls_mode() -> ControlsMode {
    if super::mnk::enabled() { ControlsMode::Auto } else { ControlsMode::Pad }
}

/// The mouse is held by Vodka's look.
pub fn mouse_captured() -> bool {
    crate::kbm_bridge::mouse_captured()
}

/// Asked the layer to let the mouse go or take it back as the menus say.
/// Vodka's poll decides that itself every time (`mnk::sample`): nothing to do.
pub fn request_sync() {}

/// The keys `bindings.ini` binds to each pad control (Vodka's stand-in pad).
pub fn bound_keys() -> Vec<(larp_core::pad::PadControl, Vec<u8>)> {
    super::mnk::bound_keys()
}

/// Mouse and keyboard is on (`bindings.ini`).
pub fn mnk_enabled() -> bool {
    super::mnk::enabled()
}
