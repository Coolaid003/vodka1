//! What the Native K&M fork's input modules asked upstream larpcity's map
//! mouse, answered by Vodka's (`crate::kbm_bridge`): the path they ask by.

/// The mouse is not the title's own now: Vodka's menus or map have it
/// (`crate::kbm_bridge::mouse_on_vodka_ui`). The fork's device keeps the
/// mouse's buttons, wheel and cursor from the title while this holds
/// (`crate::input_state::ours_now`), and the player is not in play.
pub fn is_map_active() -> bool {
    crate::kbm_bridge::mouse_on_vodka_ui()
}

/// The title's map is open.
pub fn is_map_open_now() -> bool {
    crate::kbm_bridge::map_open()
}
