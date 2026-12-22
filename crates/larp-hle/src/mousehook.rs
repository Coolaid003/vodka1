//! What the Native K&M fork's input modules asked upstream larpcity's
//! direct mouse camera, answered by Vodka's 1:1 look (`crate::kbm_bridge`).

/// The direct camera would be on: Vodka's look (whatever the fork's own
/// mouse look asks, `_native_look_asked`), which keeps that one off.
pub fn direct_camera_asked(_native_look_asked: bool) -> bool {
    crate::kbm_bridge::vodka_look()
}
