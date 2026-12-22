//! The menu pointer: the wheel: the D-pad's step in the focused list, a panel's scroll.

use super::*;

/// The step message's class (`.rdata`): slot 0 IsA (`0x2a543b0`), slot 1
/// its type (`0x2a543f0`, through `0x2a299a0` = `[0x6969c18]`).
pub(super) const STEP_MESSAGE_VTABLE: usize = 0x0631_79f0;
pub(super) const STEP_MESSAGE_SLOTS: [usize; 2] = [0x02a5_43b0, 0x02a5_43f0];
pub(super) const WHEEL_NOTCH: i32 = 120;

pub(super) static WHEELS: AtomicU64 = AtomicU64::new(0);
/// Wheel notches the title's step moved the focus by; wheel batches that moved nothing (list end).
pub(super) static WHEEL_LIST_STEPS: AtomicU64 = AtomicU64::new(0);
pub(super) static WHEEL_LIST_ENDS: AtomicU64 = AtomicU64::new(0);

pub(super) static WHEEL_REST: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// The title's step message (class `0x63179f0`), laid out as the
/// navigation's handler `0x18601e0` builds it on its stack: vtable, a zero
/// dword at `+8`, a zero byte at `+0xc`, `dx`/`dy` bytes at `+0x10`/`+0x11`.
/// The tail is zeroed room (nothing past `+0x11` was seen read).
#[repr(C, align(16))]
#[allow(dead_code)] // the fields are read by the title's code, not ours
pub(super) struct StepMessage {
    pub(super) vtable: u64,
    pub(super) zero: u32,
    pub(super) flag: u8,
    pub(super) pad: [u8; 3],
    pub(super) dx: i8,
    pub(super) dy: i8,
    pub(super) tail: [u8; 0x2e],
}

/// The title's D-pad step in `nav` (`0x232fe90`, see [`NAV_STEP`]): 2 when
/// the focus moved (and the list scrolled with it), 0/1 when it did not.
///
/// # Safety
/// The UI's owner thread (the frame look), a live nav, the calls' bytes and
/// the message class matched at install.
pub(super) unsafe fn nav_step(base: usize, nav: u64, dx: i8, dy: i8) -> u32 {
    // SAFETY: every address here is `nav` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        if !is_nav(base, nav) {
            return 0;
        }
        let message = StepMessage {
            vtable: (base + STEP_MESSAGE_VTABLE) as u64,
            zero: 0,
            flag: 0,
            pad: [0; 3],
            dx,
            dy,
            tail: [0; 0x2e],
        };
        type StepFn = unsafe extern "C" fn(u64, *const StepMessage) -> u32;
        // SAFETY: the caller's promise; the message lives across the call.
        std::mem::transmute::<usize, StepFn>(base + NAV_STEP)(nav, &message)
    }
}

/// The step a wheel notch takes in a leaf nav: up = back one row, down =
/// one row on (`dy`); a list with only a column index (`+0x19c` set,
/// `+0x1a0` = -1) is horizontal and steps by `dx`. The step's own pairing
/// (`0x232ffc0` -> `0x230b9f0`): `dx` with `+0x19c`, `dy` with `+0x1a0`;
/// the Settings list reads `-1, row` there (`leaf_grid` lines).
pub(super) fn wheel_direction(column: i32, row: i32, notch_up: bool) -> (i8, i8) {
    let step = if notch_up { -1 } else { 1 };
    if row == -1 && column != -1 { (step, 0) } else { (0, step) }
}

/// Stick deflection per wheel notch handed to the panel: the panel moves by
/// its own speed (`0x232d1c0`: speed `[0x1a326f0(+0xa0)]` times the frame time
/// times the deflection), so one notch = 8 frames' worth of the right stick
/// pushed all the way.
pub(super) const WHEEL_PANEL_STICK: f32 = 8.0;
pub(super) static WHEEL_PANEL_SCROLLS: AtomicU64 = AtomicU64::new(0);

pub(super) const SECONDARY_SCROLL_HANDLER_CODE: [u8; 16] =
    [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x38, 0x48, 0x8b, 0x02, 0x48, 0x8d, 0x5c, 0x24];
pub(super) const SECONDARY_SCROLL_SPEED: usize = 0x0232_d1c0;
pub(super) const SECONDARY_SCROLL_SPEED_CODE: [u8; 16] =
    [0x56, 0x48, 0x83, 0xec, 0x50, 0xc5, 0x78, 0x29, 0x44, 0x24, 0x40, 0xc5, 0xf8, 0x29, 0x7c, 0x24];
pub(super) const ANALOG_SECONDARY_TYPE_READ: usize = 0x02a4_f500;
pub(super) const ANALOG_SECONDARY_TYPE_READ_CODE: [u8; 9] = [0x8b, 0x05, 0x52, 0xa7, 0xf1, 0x03, 0x89, 0x01, 0xc3];
pub(super) const ANALOG_SECONDARY_TYPE_ID: usize = 0x0696_9c58;
pub(super) const ANALOG_SECONDARY_TYPE_VALUE: u32 = 0xe68e_3e29;
/// Widgets walked at most when looking for the panel under the mouse.
pub(super) const PANEL_WALK_MAX: usize = 4096;

/// The `uiScreenSecondaryScrollBehavior` of the smallest visible widget of
/// the screen (`top`'s tree, hidden branches skipped) whose rect holds `p`:
/// (behaviour, widget, rect).
///
/// # Safety
/// The UI's owner thread (the frame look), the calls' bytes matched at install.
pub(super) unsafe fn secondary_scroll_at(base: usize, top: u64, p: [f32; 2]) -> Option<(u64, u64, [f32; 4])> {
    // SAFETY: every address here is `top` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let s = SECTIONS.get()?;
        let mut best: Option<(u64, u64, [f32; 4])> = None;
        let mut stack = vec![top];
        let mut walked = 0usize;
        while let Some(w) = stack.pop() {
            walked += 1;
            // The UI's root itself is not tested (only what hangs from it).
            if walked > PANEL_WALK_MAX || (w != top && !widget_visible(w)) || !is_widget(w) {
                continue;
            }
            if let Some(list) = behaviour_list(s, w) {
                let panel = list.into_iter().find(|&b| {
                    heap_object(s, b, SECONDARY_SCROLL_BYTES)
                        // SAFETY: checked first; a behaviour starts with its vtable.
                        && rd::<u64>(b) == (base + SECONDARY_SCROLL_VTABLE) as u64
                });
                if let Some(b) = panel {
                    // SAFETY: the caller's promise; a visible widget.
                    let r = widget_rect(base, w);
                    let area = |r: &[f32; 4]| r[2] * r[3];
                    if contains(&r, p) && best.as_ref().is_none_or(|(_, _, br)| area(&r) < area(br)) {
                        best = Some((b, w, r));
                    }
                }
            }
            // SAFETY: the caller's promise; a visible widget.
            stack.extend(widget_children(base, w));
        }
        best
    }
}
/// Wheel notches not yet applied (+ up, - down).
pub(super) static WHEEL_STEPS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
