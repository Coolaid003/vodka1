//! The mouse on the title's list menus (pause menu, start screens), build
//! 1.0.2.1 (RVAs from the preferred base `0x140000000`). `LARP_MENU_POINTER`:
//! `1` (default when `LARP_MENU_CURSOR=1`) acts, `0` is off.
//!
//! Why: a test run showed the menus have only focus behaviours
//! (`uiScreenFocusable/Selectable/NavigationBehavior`), no cursor ones, so
//! `INPUT_CURSOR_*` (`crate::menumappings`) moves nothing. While a menu with
//! the cursor actions is on (`crate::contextprobe::cursor_context_active`),
//! the mouse is let go and not on the world map (`crate::mapmouse` owns it)
//! and the `F10` menu is closed, this module:
//! - no input is simulated (no pad pulses): everything goes through the
//!   title's functions, inside the title's own calls of the screen's
//!   navigation ("looks");
//! - hover: the focusable item under the mouse (against the last look's
//!   rects; only a real move of a few pixels retargets it) gets the focus at
//!   the next look: same nav, the title's `0x232ed00(nav, centre)`; another
//!   nav (panel), first the branch that had the focus under the common parent
//!   loses it (`0x232e8a0`, what the D-pad's move between panels does), then
//!   `0x232ed00`. (`0x232ed00` alone between panels left two or three items
//!   lit.)
//! - mouse on no item: the focused item gets the title's "lost the focus"
//!   message (`0x230b540(item, 0)`; the nav's index stays) and "got the
//!   focus" (`0x230b790`) when the mouse is back on it. In a test run the
//!   item stayed lit: the visual is read elsewhere; the dumps log the focus
//!   behaviour's bytes per item (the PC build of the same UI: `uiScreenFocusableBehavior +0x20` bit
//!   `0x100` = hover) to find it.
//! - wheel: one D-pad step per notch in the focused list, the title's own
//!   step (`0x232fe90` with its step message `0x63179f0 {dx, dy}`, what the
//!   navigation's handler `0x18601e0` sends for a direction): the list
//!   scrolls with the focus (`0x232ffc0` -> `0x2a28b90` bring into view,
//!   `0x57ceda0` -> `0x232e4f0` scroll/`FocusLinearIndex`), also to rows a
//!   virtualizing list has not built yet. The PC build of the same UI does the same: its screen
//!   listener's `Wheel` (`4c4bc8` -> `4df358`) calls the nav's step
//!   `4b382c(nav, dir, dir)`. (`0x232ed00`, used earlier, only focuses
//!   a built row and never scrolls: the focus left the screen, measured in
//!   a test log.) Wheel and keys suspend the hover
//!   until the mouse really moves;
//! - left click on an item: focused natively; accepting it: no native path
//!   found yet (nothing pressed, logged); right click (back): same.
//! - per frame: the looks run in the UI's per-frame update (`0x31f560`,
//!   after its queue drain `0x31f670`: owner thread, data store locked);
//!   hover = `Widget::SetHovered` (`0x2a2fb80`) on the item under the mouse,
//!   the cursor manager the title lost (the PC build of the same UI `4df57c`), rebuilt here;
//!
//! Read from the 1.0.2.1 binary for this module (`uiScreenNavigationBehavior`,
//! vtable `0x1461b9f10`, 0x1b8 bytes):
//! - `+0x30` widget holder (widget = `[holder + 0x10]`, `0x1530dc70`),
//!   `+0x3c` active byte, `+0x60`/`+0x68` (u16) child navigation behaviours
//!   (registered by `0x232fc80`), `+0x70` parent navigation, `+0x78` focus
//!   state (`0x230b6e0` sets it; `+0x150`/`+0x154` its two indices),
//!   `+0x159` bit 4 "items are the widget's children", `+0x19c`/`+0x1a0`
//!   grid indices (`0x232e8f0`/`0x232e910`), `+0x1a8` must be non-zero for
//!   `0x232ed00` to focus in a leaf, `+0x1b1` "has the focus" (`0x232e930`).
//! - `0x232ed00(nav, &point)`: for a nav with child navs, the child whose
//!   widget's centre is nearest the point (recursing into it); for a leaf,
//!   the nearest focusable child widget (`0x2a295e0` = widget `vt+0x330`
//!   walks the children with a functor `{ctx, fn, 0x1422e66b0, 0x140004380}`,
//!   `fn(ctx, child)`, 1 = stop), then sets the focus (`0x230b6e0`), the
//!   indices, the "has focus" byte and tells the parents (`0x232e720`).
//!   Focusable: `0x0c80b90(widget)` in a leaf, `0x232f250(widget)` for a
//!   child nav's widget.
//! - `0x108abf0(widget, &rect)`: the widget's rect `{x, y, w, h}` with the
//!   parents' offsets (`0x108ac40` + `0x108ac70`); the centre is
//!   `xy + 0.5 * wh` (`0x2a29640`, 0.5 at `0x145fc6edc`).
//! - `0x232f110(nav)`: the focused leaf widget under a nav.
//! - Class tests (after the crash at `larp-image+0x230a693`): an
//!   object is a widget only by the title's `0x5359d40` (`vt[3]` IsA with the
//!   widget type of `0x66a3d0`), asked only of a heap object (VirtualQuery)
//!   whose `.rdata` vtable has an IsA-shaped slot 3; a widget's behaviour
//!   list (`+0x78`, `{data, u16 count}`) is walked here, not by `0x0c80c30`.
//!
//! Where it runs: the navigation class's vtable slots 8 (`0x18601e0`, its
//! event handler), 10, 13 and 15 (empty functions the UI calls) point at a
//! thunk that notes the object and, on whatever thread the title runs that
//! call (a test run saw the event handler on many threads: the UI runs as
//! jobs), looks at that nav's own screen only (its root through `+0x70`),
//! one look at a time (`try_lock`), at most every ~8 ms per screen; then it
//! jumps to the title's function. Slot 0 (`0x232f510`, destructor)
//! forgets the object. Only the pointers in `.rdata` change, before the
//! title runs, and only when every function used has build 1.0.2.1's
//! bytes (`crate::vtslot`: a slot another hook of the layer took still
//! checks against the function it held).
//!
//! Lines: `menu pointer: ...` (items on screen with pointer, index, focus and
//! rect; each focus moved, each click, a summary every ~5 s).
//!
//! Hook pattern as `crate::mapmouse` (ported from Darner, GPL-3.0, TrustNo1,
//! git.gtahub.st/trustno1/Darner, release v2026.12.04.01); this module is
//! under the same licence.

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Instant;

use larp_loader::callhook;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc, VirtualProtect,
};
use windows_sys::Win32::UI::WindowsAndMessaging as wm;
pub mod ui;
use ui::*;
mod hover;
use hover::*;
mod screens;
use screens::*;
mod click;
use click::*;
mod wheel;
use wheel::*;
mod tabs;
use tabs::*;
mod map;
use map::*;

const PREFERRED: usize = 0x1_4000_0000;

const NAV_FIRST: [usize; 3] = [0x0232_f510, 0x0232_f590, 0x0232_e340];
/// The slots taken: (slot, the function it holds in build 1.0.2.1).
const NAV_SLOTS: [(usize, usize); 5] = [
    (0, 0x0232_f510),
    (8, 0x0186_01e0),
    (10, 0x0595_5790),
    (13, 0x0000_4380),
    (15, 0x0000_4380),
];
const SLOT_DTOR: u32 = 0;

/// The title's functions called, with their first bytes in build 1.0.2.1.
const FOCUS_NEAREST: usize = 0x0232_ed00;
/// The navigation's "focus state from the focused widget" (`0x57ceda0`, the
/// nav in rcx, nothing else read): finds the focused item, its grid x/y
/// (`0x2a824f0`) and calls `0x232e4f0(nav, name, x, y, ...)`, which stores
/// `FocusLinearIndex` (`nav + 0x1a4`) and notifies its bindings
/// (`0x1a3f260`). The D-pad's `nav.step` calls it after each move
/// (ui-trace-completo trecho 12, q33316: `scroll_state` ->
/// `focus_linear_index rdx=0xe66bd5c6 r8=6 r9=6`); `0x232ed00` does not. The
/// Progress grid's panel and counter follow `navigable.FocusLinearIndex`
/// (XML: bound one way to `progress.DataProvider.CurrentItemIndex`).
const FOCUS_SYNC: usize = 0x057c_eda0;
const FOCUS_SYNC_CODE: [u8; 16] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x38, 0x66, 0x83, 0x79, 0x68];
static FOCUS_SYNC_OK: AtomicBool = AtomicBool::new(false);
const FOCUS_NEAREST_CODE: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0xe8, 0x00, 0x00,
    0x00,
];
/// The item's focus state, as `0x230b540`/`0x230b790` set it: the type id of
/// its focus behaviour (`0x0c80c20` reads `[0x14685aaa0]`), the behaviour
/// lookup in a widget's list (`0x0c80c30`) and the "the widget keeps it
/// itself" test (`0x230b170`): widget `+0x1c1` (`0x2a320b0`) or behaviour
/// `+0x40` (`0x230b020`).
const FOCUS_TYPE_READ: usize = 0x00c8_0c20;
const FOCUS_TYPE_READ_CODE: [u8; 9] = [0x8b, 0x05, 0x7a, 0x9e, 0xbd, 0x05, 0x89, 0x01, 0xc3];
const BEHAVIOUR_FIND: usize = 0x00c8_0c30;
const BEHAVIOUR_FIND_CODE: [u8; 9] = [0x48, 0x83, 0xec, 0x28, 0x48, 0x85, 0xc9, 0x74, 0x11];
/// `uiScreenHotkeyBehavior` (the tab bars' LB/RB are candidates): its
/// vtable, slots 0..2 and the slots noted (0 destructor, 8 event handler).
const HOTKEY_VTABLE: usize = 0x061b_ea00;
const HOTKEY_FIRST: [usize; 3] = [0x0232_cec0, 0x022f_9850, 0x0067_f210];
const HOTKEY_SLOTS: [(usize, usize); 2] = [(0, 0x0232_cec0), (8, 0x00f2_c1d0)];
/// The UI's per-frame update (`0x31f560`, the game skeleton's entry of hash
/// `0x2a907de0`): takes the UI owner object `[0x149e24e10]` for its thread,
/// locks the UI data store `[0x149e24da8]` and drains the UI message queue
/// (`call 0x31f670` at `0x31f5f2`). Our cursor update runs right after that
/// call returns: the UI's owner thread, the store locked, the queue drained
///.
const FRAME_UPDATE: usize = 0x0031_f560;
const FRAME_UPDATE_CODE: [u8; 9] = [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x28];
const QUEUE_DRAIN_SITE: usize = 0x0031_f5f2;
const QUEUE_DRAIN: usize = 0x0031_f670;
const QUEUE_DRAIN_CODE: [u8; 5] = [0x56, 0x48, 0x83, 0xec, 0x50];
/// The UI manager's own update (a vtable slot, `0x14619bd38`): it takes the
/// manager's lock (`this + 0x8cd18`, the `[0x1474f8af8]` of `0x31f560`) and
/// drains the same queue (`this + 0x9fc30`, `[0x149e24e10]`) at `0xcab13e`.
/// On the screens before a game is loaded (Terms, account selection) it is
/// what drains the queue; the skeleton's `0x31f560` does not run there.
const MANAGER_UPDATE: usize = 0x00ca_b0f0;
const MANAGER_UPDATE_CODE: [u8; 13] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30, 0xc5, 0xf8, 0x29, 0x74, 0x24, 0x20];
const MANAGER_DRAIN_SITE: usize = 0x00ca_b13e;
const UI_OWNER: usize = 0x09e2_4e10;
/// Type ids (as the classes' "type id" getters read them) of
/// `uiScreenSelectableBehavior` (`0x232ccd0` reads `[0x146868c70]`), the tab's
/// selectable (`0x1461ba540`, `0x232a000` reads `[0x146869000]`) and the ranged
/// value behaviour (`0x1461b89a0`, `0x23367c0` reads `[0x146867658]`).
const SEL_TYPE_READ: usize = 0x0232_ccd0;
const SEL_TYPE_READ_CODE: [u8; 9] = [0x8b, 0x05, 0x9a, 0xbf, 0x53, 0x04, 0x89, 0x01, 0xc3];
const TAB_TYPE_READ: usize = 0x0232_a000;
const TAB_TYPE_READ_CODE: [u8; 9] = [0x8b, 0x05, 0xfa, 0xef, 0x53, 0x04, 0x89, 0x01, 0xc3];
const RANGED_TYPE_READ: usize = 0x0233_67c0;
const RANGED_TYPE_READ_CODE: [u8; 9] = [0x8b, 0x05, 0x92, 0x0e, 0x53, 0x04, 0x89, 0x01, 0xc3];
const RANGED_TYPE_ID: usize = 0x0686_7658;
/// The ranged value behaviour (`0x1461b89a0`): one step `0x2336470(this, dir)`
/// (slot 29), a normalized position `0x2336600(this, t: f32)` (slot 30).
const RANGED_STEP: usize = 0x0233_6470;
const RANGED_STEP_CODE: [u8; 10] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x85, 0xd2, 0x0f, 0x84];
/// The tab's selectable (`0x1461ba540`): slots 0..2 and the ones noted.
const TAB_VTABLE: usize = 0x061b_a540;
const TAB_FIRST: [usize; 3] = [0x0232_9990, 0x022f_9850, 0x0232_9660];
const TAB_SLOTS: [(usize, usize); 2] = [(0, 0x0232_9990), (8, 0x0232_9a90)];
/// The tab control (`0x1461ba3e0`, 0x2d8 bytes): type id read by `0x232c380`
/// (`[0x146868fb8]`), current index `+0x290`, count `+0x288`; `0x232be50(this,
/// old, dir)` applies a new index (what LB/RB's `0x232be00`/`0x232bdb0` call
/// after writing `+0x290`).
const CONTROL_TYPE_READ: usize = 0x0232_c380;
const CONTROL_TYPE_READ_CODE: [u8; 9] = [0x8b, 0x05, 0x32, 0xcc, 0x53, 0x04, 0x89, 0x01, 0xc3];
/// The adjustable behaviour base (`uiScreenAdjustableBehaviorBase`, 0xa0
/// bytes; type id read by `0x23330c0`, `[0x146867ff0]`): its message handler
/// (slot 21, `0x2332a60`) takes the left/right message whose type
/// `0x2333060(+0x90, +0x94, &type)` gives, then `vt+0xe0(this, msg)` reads the
/// direction as the signed byte `msg+8` (`0x2335d00` → `vt+0xe8`, the step).
const ADJ_TYPE_READ: usize = 0x0233_30c0;
const ADJ_TYPE_READ_CODE: [u8; 9] = [0x8b, 0x05, 0x2a, 0x4f, 0x53, 0x04, 0x89, 0x01, 0xc3];
/// The navigation's step by a direction (`0x232fe90(nav, &message)`): the
/// one caller is the navigation's handler `0x18601e0` (D-pad message
/// `0xf700add2`), which builds the step message on its stack. For the
/// message type `0xc80b7bdc` it reads `dx`/`dy` as bytes at `+0x10`/`+0x11`
/// (`0x232ff3e`), steps with `0x232ffc0(nav, dx, dy)` (child navs: the
/// focused one first; leaf: the next index, `0x230b6e0` focus,
/// `0x2a28b90` bring into view) and, on 2 (moved), `0x57ceda0` (scroll
/// state, `FocusLinearIndex`) and the moved message to the listeners
/// (`0x23c2c40`). Returns 0 (no move: end of the list), 1 or 2.
const NAV_STEP: usize = 0x0232_fe90;
const NAV_STEP_CODE: [u8; 24] = [
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x38, 0x48, 0x8b, 0x02, 0x48, 0x8d, 0x5c, 0x24, 0x34, 0x48, 0x89,
    0xcf, 0x48, 0x89, 0xd6, 0x48,
];
/// `movsx ebx, byte [rsi+0x10]; movsx r8d, byte [rsi+0x11]`: the step's bytes.
const NAV_STEP_BYTES_AT: usize = 0x0232_ff3e;
const NAV_STEP_BYTES_CODE: [u8; 9] = [0x0f, 0xbe, 0x5e, 0x10, 0x44, 0x0f, 0xbe, 0x46, 0x11];
/// `cmp eax, 0xc80b7bdc` in the step: the message type it reads as bytes.
const NAV_STEP_TYPE_CMP: usize = 0x0232_feef;
const NAV_STEP_TYPE_CMP_CODE: [u8; 5] = [0x3d, 0xdc, 0x7b, 0x0b, 0xc8];
const STEP_MESSAGE_TYPE_ID: usize = 0x0696_9c18;
const STEP_MESSAGE_TYPE: u32 = 0xc80b_7bdc;
const FOCUSED_WIDGET_CODE: [u8; 13] = [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xc8, 0x66, 0x83, 0x78, 0x68, 0x00];
const WIDGET_TYPE_READ: usize = 0x0066_a3d0;
const WIDGET_TYPE_READ_CODE: [u8; 9] = [0x8b, 0x05, 0x12, 0xa7, 0x30, 0x06, 0x89, 0x01, 0xc3];
/// The widget base class's IsA (slot 3 of `0x146310470`, its vtable).
const WIDGET_ISA: usize = 0x02a2_c600;
const HOTKEY_BYTES: u64 = 0xa8;
/// The Settings screen's tab bar is not a `uiScreenTabControlBehavior`: it
/// is a widget, `rage__fwuiTabHeaderControl` (`COR_TabHeaderControl` in
/// `SCRN_SettingsMenu`, vtable `0x1463149a0`, 0x350 bytes; type id
/// `[0x146975dc8]` = joaat of the name, read by `0x2a2fd10`), whose tab
/// items are `rage__fwuiTabItemControl` widgets (`controls/user/tab_shard`,
/// type id `[0x146975b80]`, `0x2a2c1c0`). Read in the binary:
/// - `+0x310`: the items' container path holder (`0x2a2c040`: widget
///   `[holder + 8]`), its children (`+0x16c`/`+0x170`) are the tabs and
///   their index is the tab index; `+0x33c` current index; `+0x34d` = 2 while
///   a change runs (the LB/RB handler finishes it first);
/// - `0x2a2eb70(header, index, forward)`: select a tab (what the LB/RB
///   handler `0x2a2e820`, message `rage__fwuiInputMessageItemNavigatePage`,
///   calls after `0x2a2ea40` next / `0x2a2ead0` previous visible index).
const TAB_HEADER_TYPE_READ: usize = 0x02a2_fd10;
const TAB_HEADER_TYPE_READ_CODE: [u8; 9] = [0x8b, 0x05, 0xb2, 0x60, 0xf4, 0x03, 0x89, 0x01, 0xc3];
const TAB_ITEM_TYPE_READ: usize = 0x02a2_c1c0;
const TAB_ITEM_TYPE_READ_CODE: [u8; 9] = [0x8b, 0x05, 0xba, 0x99, 0xf4, 0x03, 0x89, 0x01, 0xc3];
/// The pad A's message type (`rage__fwuiInputMessageAccept`, `[0x1469697a0]`,
/// read by `0x2a506f0`). A list row of the Settings can have two selectables
/// (`settings_list_item_radio_toggle`: `selectable` waits for Accept and
/// fires `radio_button_pressed` → `0x23accd0`, the preview;
/// `restoreDefaultsSingleHotkey` waits for `ResetDefaultSingleOption`,
/// `[0x146969860]`): the click goes to the one that waits for Accept.
const ACCEPT_TYPE_READ: usize = 0x02a5_06f0;
const ACCEPT_TYPE_READ_CODE: [u8; 9] = [0x8b, 0x05, 0xaa, 0x90, 0xf1, 0x03, 0x89, 0x01, 0xc3];
const NAV_FOCUS_INDEX: u64 = 0x150;
const NAV_GRID: u64 = 0x19c;
const NAV_HAS_FOCUS: u64 = 0x1b1;
const LIVE_MAX: usize = 64;
/// A nav counts as on screen while one of its slots ran this recently.
const LIVE_FRESH_US: u64 = 300_000;
const TICK_EVERY_US: u64 = 8_000;
const SUMMARY_EVERY_US: u64 = 5_000_000;
const ACTION_LINES: u32 = 40;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Off,
    On,
}

/// `LARP_MENU_POINTER`; unset: on with `LARP_MENU_CURSOR`.
static MODE: LazyLock<Mode> = LazyLock::new(|| {
    // Upstream's Input mode Gamepad: no mouse on the menus.
    use crate::modules::gameinput::mouse::{ControlsMode, controls_mode};
    if controls_mode() == ControlsMode::Pad {
        return Mode::Off;
    }
    if larp_core::switch::tri("LARP_MENU_POINTER").unwrap_or_else(|| larp_core::switch::on("LARP_MENU_CURSOR")) {
        return Mode::On;
    }
    Mode::Off
});

static LIVE: [AtomicU64; LIVE_MAX] = [const { AtomicU64::new(0) }; LIVE_MAX];
static LIVE_SEEN: [AtomicU64; LIVE_MAX] = [const { AtomicU64::new(0) }; LIVE_MAX];
static LAST_TICK_US: AtomicU64 = AtomicU64::new(0);
static NEXT_SUMMARY_US: AtomicU64 = AtomicU64::new(0);
static SLOT_CALLS: [AtomicU64; NAV_SLOTS.len()] = [const { AtomicU64::new(0) }; NAV_SLOTS.len()];
static TICKS: AtomicU64 = AtomicU64::new(0);
/// The mouse over the client area (share of it), and counters of its moves
/// and left clicks (the window's thread writes, the looks read).
static POS_X: AtomicU32 = AtomicU32::new(0x3f00_0000);
static POS_Y: AtomicU32 = AtomicU32::new(0x3f00_0000);
static STATE: Mutex<State> = Mutex::new(State::new());

thread_local! {
    static IN_TICK: Cell<bool> = const { Cell::new(false) };
    /// The look runs from the UI's per-frame update (the owner thread).
    static FROM_FRAME: Cell<bool> = const { Cell::new(false) };
    /// Calls of the queue drain under way on this thread: their real return.
    static DRAIN_CALLS: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn now_us() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_micros() as u64
}

/// Per root: the items' signature, since when, and whether the settled
/// dump was written; the last look.
#[derive(Clone, Copy)]
struct RootSeen {
    root: u64,
    last_tick_us: u64,
    /// The mouse moves this root (without the focus) looked at last.
    moves_seen: u64,
}

// ---------------------------------------------------------------------------
// The look at a screen (from its navigation's own calls).
// ---------------------------------------------------------------------------

struct State {
    seen: Vec<RootSeen>,
    focus_logged: u64,
    action_lines: u32,
    /// The item whose highlight we took off (mouse off every item), if any.
    dimmed: u64,
    /// The item we set hovered (`0x2a2fb80`), if any.
    hovered: u64,
    /// The last non-zero focused item; the moves already looked at; the last cursor line.
    last_focus: u64,
    /// The item the cursor stands for (changes on real moves only).
    pointer: u64,
    /// A bar being dragged: (item, ranged behaviour, bar rect), last position.
    drag: Option<(u64, u64, [f32; 4])>,
    drag_t: f32,
    /// The tab control of the screen and its header widgets in index order.
    tab_control: u64,
    tab_headers: Vec<u64>,
    /// The screen's `rage__fwuiTabHeaderControl` (Settings' tab bar), if any.
    tab_header: u64,
    moves_seen: u64,
    cursor_logged: (u64, u64, u64, u64),
    /// The tabs of the focused screen (scanned every ~0.25 s) and for which root.
    tabs: Vec<(u64, u64)>,
    tabs_root: u64,
    tabs_scan_us: u64,
}

impl State {
    const fn new() -> Self {
        Self {
            seen: Vec::new(),
            focus_logged: 0,
            action_lines: 0,
            dimmed: 0,
            hovered: 0,
            last_focus: 0,
            pointer: 0,
            drag: None,
            drag_t: -1.0,
            tab_control: 0,
            tab_headers: Vec::new(),
            tab_header: 0,
            moves_seen: 0,
            cursor_logged: (0, 0, 0, 0),
            tabs: Vec::new(),
            tabs_root: 0,
            tabs_scan_us: 0,
        }
    }

    fn line(&mut self) -> bool {
        self.action_lines += 1;
        self.action_lines <= ACTION_LINES
    }
}

/// The mouse may act on a menu now: a cursor context on, the mouse let go,
/// no world map, no `F10` menu.
fn menu_on() -> bool {
    BASE.load(Ordering::Relaxed) != 0
        && *MODE == Mode::On
        && context_steady()
        && !crate::modules::gameinput::mouse::mouse_captured()
        && (!crate::mapmouse::is_map_open_now() || map_on())
        && !crate::settings::is_open()
}

/// A cursor context is on, or was less than [`CONTEXT_GRACE_US`] ago:
/// switching tabs or screens drops it for a few frames (a test run), which
/// must not stop the mouse (`crate::menucursor` decides the capture).
fn context_steady() -> bool {
    let now = now_us();
    if crate::contextprobe::cursor_context_active() {
        CONTEXT_LAST_ON_US.store(now.max(1), Ordering::Relaxed);
        return true;
    }
    let last = CONTEXT_LAST_ON_US.load(Ordering::Relaxed);
    last != 0 && now.saturating_sub(last) < CONTEXT_GRACE_US
}

const CONTEXT_GRACE_US: u64 = 300_000;
static CONTEXT_LAST_ON_US: AtomicU64 = AtomicU64::new(0);
/// A menu with the cursor actions is on (the probe's lines), whatever the mouse does.
fn menu_shown() -> bool {
    context_steady()
        && (!crate::mapmouse::is_map_open_now() || map_on())
        && !crate::settings::is_open()
}

// ---------------------------------------------------------------------------
// The world map's side bar and tab bar.
//
// The map screen (`map_scripted/screens/map_scripted_tab_map`, `SCRN_Map`)
// has, besides the map (`UIMapViewNavigable` + `uiMapCursorBehavior`, which
// `crate::mapmouse` drives: cursor, click, drag, wheel):
// - the side bar `VB_LeftSide/PRE_Map_Index`: the legend list `SV_List` and
//   the filter toolbar `SP_Filter_Toolbar`, items with
//   `uiScreenFocusableBehavior` + `uiFocusedScriptEventBehavior`
//   (`IndexListItem` / `FilterToolbarItem` on the channel `MAP_MENU`), under
//   two `uiScreenNavigationBehavior`s (`navigable`, enabled by
//   `UiMapDataProvider._isMapIndexNavigable`). The blade opens
//   (`anim_in` = `map_index_blade_open`, header and filters visible) on
//   `UiMapDataProvider._isMapIndexOpen`, which the map's script sets when the
//   FOCUS goes into that list (the focused item's script event): with the
//   pad, the navigation's move between panels. Here: the item under the mouse
//   gets the focus by the same native calls the menus use (`focus_native`:
//   `0x232e8a0` on the branch that had it, then `0x232ed00`), so the title's
//   own focus event opens the blade. No hover visual in those prefabs other
//   than the focus one (`uiBehaviorStyledState`).
// - the tab bar `map_scripted/controls/header_tab_group`
//   (`rage__fwuiTabHeaderControl` `COR_TabHeaderControl`, four
//   `rage__fwuiTabItemControl` `PRE_Tab_*`, arrows `ICON_Left`/`ICON_right`
//   inside its grid `GRD_TabGroup`): the Settings' class, clicked with
//   `0x2a2eb70` (no hover state in the prefab: click and wheel only).
// The screen's widget tree is reached from the map's cursor behaviour (its
// update noted through vtable slot 7), its navigations by walking that tree.
// Clicks and the wheel on the map itself stay `crate::mapmouse`'s: this part
// acts only inside the rects it publishes ([`map_ui_at`]).
// ---------------------------------------------------------------------------

/// The mouse (share of the client area) is on the map's tab bar or side bar:
/// a click or the wheel there is this module's, not the map's. For
/// `crate::mapmouse` too (its click, drag and wheel would skip these rects).
pub(crate) fn map_ui_at(pos: [f32; 2]) -> bool {
    let ui = lock(&MAP_UI);
    let now = now_us();
    if ui.at_us == 0 || now.saturating_sub(ui.at_us) > 500_000 {
        return false;
    }
    contains(&ui.header, pos) || ui.side.iter().any(|(_, r, at)| now.saturating_sub(*at) <= 300_000 && contains(r, pos))
}

/// One look at `root`'s screen, from a call of the title on that screen's
/// navigation (whatever thread runs it; `st` is held, so one look at a time).
///
/// # Safety
/// Inside a call of the title on `root`'s tree, the calls' bytes matched at install.
unsafe fn tick(base: usize, st: &mut State, root: u64, thread: u32) {
    // SAFETY: every address here is `root` (a navigation the title called us for, or one found in
    // its tree: the caller's promise), the items, widgets and behaviours read out of it, on the
    // UI's owner thread (the title's own call or its per-frame update), and the title's functions
    // at `base`, whose bytes matched at install.
    unsafe {
        let now = now_us();
        if !menu_shown() {
            lock(&CACHE).clear();
            st.dimmed = 0;
            st.hovered = 0;
            return;
        }
        // At most one look per root every ~8 ms.
        let slot = match st.seen.iter().position(|s| s.root == root) {
            Some(i) => i,
            None => {
                if st.seen.len() >= 16 {
                    st.seen.remove(0);
                }
                st.seen.push(RootSeen {
                    root,
                    last_tick_us: 0,
                    moves_seen: MOVES.load(Ordering::Relaxed),
                });
                st.seen.len() - 1
            }
        };
        if now.saturating_sub(st.seen[slot].last_tick_us) < TICK_EVERY_US {
            return;
        }
        st.seen[slot].last_tick_us = now;
        // A screen without the focus (another list of the page, the map's side
        // bar while its opened panel has it): its items from a scan at most every
        // ~0.25 s, and only the mouse on one of them is looked at (a test run).
        if is_nav(base, root)
            // SAFETY: a validated nav.
            && rd::<u8>(root + NAV_HAS_FOCUS) == 0
        {
            TICKS.fetch_add(1, Ordering::Relaxed);
            note_tick_thread(thread);
            // SAFETY: the caller's promise.
            unfocused_look(base, st, root, slot);
            return;
        }
        // SAFETY: the caller's promise.
        let roots = roots(base, root);
        if roots.is_empty() {
            return;
        }
        TICKS.fetch_add(1, Ordering::Relaxed);
        note_tick_thread(thread);
        // SAFETY: a validated nav.
        let has_focus = rd::<u8>(root + NAV_HAS_FOCUS) != 0;
        if has_focus {
            FOCUS_TICKS.fetch_add(1, Ordering::Relaxed);
            // The keyboard page: the focused screen's widget and the focused
            // row's width (its wide layout check).
            if let Some(r) = roots.first() {
                crate::keymapscreen::note_ui_widget(r.widget as usize);
                if let Some(item) = r.items.iter().find(|i| i.widget == r.focused) {
                    crate::keymaprow::note_focus_rect(item.rect, r.canvas);
                }
            }
        }

        // What the window's thread and the pad's poll work from.
        let r = &roots[0];
        // Only a screen with the focus, a focused item and items is worked
        // against; a screen that lost it (another tab, a hidden one) is dropped.
        // (A focused item that reads 0 -- e.g. while its focus visual is off -- keeps the screen.)
        let usable = has_focus && !r.items.is_empty();
        note_root(root, usable, has_focus, r.focused, r.items.len(), now);
        if !usable {
            return;
        }
        // Another screen with the focus in another input context won the input
        // (`note_root`): this one's look does not hover or click.
        if root_set_aside(root, now) {
            return;
        }
        // The focused item (the last one seen while it reads 0).
        if r.focused != 0 {
            st.last_focus = r.focused;
        }
        let focus = if r.focused != 0 { r.focused } else { st.last_focus };
        if focus != st.focus_logged {
            if st.focus_logged != 0
                && now.saturating_sub(LAST_STEP_US.load(Ordering::Relaxed)) > STEP_WAIT_US
                && !HOVER_SUSPENDED.load(Ordering::Relaxed)
            {
                suspend_hover("keys or pad moved the focus");
            }
            st.focus_logged = focus;
            if st.dimmed != 0 && st.dimmed != focus {
                // The keys moved the focus: the title lit the new item itself.
                st.dimmed = 0;
            }
            if let Some(i) = r.items.iter().find(|i| i.widget == focus)
                && st.line()
            {
                tracing::info!(
                    root = format_args!("{root:#x}"),
                    leaf = format_args!("{:#x}", i.leaf),
                    item = format_args!("{focus:#x}"),
                    index = i.index,
                    rect = ?i.rect,
                    thread,
                    "menu pointer: the title's focus is now on this item"
                );
            }
        }
        if !menu_on() {
            // F10 menu, world map or captured mouse: nothing of ours stays lit.
            if FROM_FRAME.with(Cell::get) && (st.hovered != 0 || st.dimmed != 0) {
                for i in &r.items {
                    // SAFETY: the owner thread; live items of this look.
                    if i.widget == st.hovered && hover_byte(base, i.widget).is_some_and(|b| b != 0) {
                        // SAFETY: as above.
                        set_hovered(base, i.widget, false);
                    }
                    if i.widget == st.dimmed && i.widget == focus {
                        // SAFETY: as above.
                        highlight(base, i.widget, true);
                    }
                }
                st.hovered = 0;
                st.pointer = 0;
                st.dimmed = 0;
                st.drag = None;
            }
            return;
        }
        // Changes only from the UI's per-frame update (its owner thread) once it runs.
        if frame_live() && !FROM_FRAME.with(Cell::get) {
            return;
        }
        // The cursor manager the title lost (the PC build of the same UI `4df57c`), every frame: one
        // highlight, where the mouse is. On a real move onto another item the
        // focus goes there (`0x232ed00`, `0x232e8a0` between panels) and the hover
        // with it (`Widget::SetHovered` `0x2a2fb80`); on no item, no hover and the
        // focused item's focus visual off (`0x230b540`, the nav keeps its index);
        // keys / pad / wheel take the focus back (hover off until the mouse moves).
        let pos = [f32::from_bits(POS_X.load(Ordering::Relaxed)), f32::from_bits(POS_Y.load(Ordering::Relaxed))];
        // The keyboard page's keys on the right: the key under the mouse is the
        // row's selected key (on a real move only; the arrows choose it too).
        if crate::keymaprow::desc_value() && crate::keymapscreen::page_shown() {
            static LAST_MOVES: AtomicU64 = AtomicU64::new(0);
            let moves = MOVES.load(Ordering::Relaxed);
            if LAST_MOVES.swap(moves, Ordering::Relaxed) != moves
                && let Some(p) = ui_point(&r.canvas, pos)
                && let Some(item) = r.items.iter().find(|i| contains(&i.rect, p))
                && let Some((row, _)) = keymap_row_of(item.widget)
            {
                // SAFETY: the owner thread; a live item of this look.
                let slot = keymap_slot_at(base, item, p[0], None);
                crate::keymapscreen::hover_slot(row, slot);
            }
        }
        // The world map's screen: only the side bar's items are the mouse's here
        // (an item as large as the map is the map, `crate::mapmouse`'s).
        let on_map = map_on();
        let ours = |i: &Item| !on_map || !map_item_is_map(&r.canvas, &i.rect);
        if on_map {
            let mut rects: Vec<[f32; 4]> = r.items.iter().filter(|i| ours(i)).map(|i| share_of(&r.canvas, &i.rect)).collect();
            let mut leaves: Vec<u64> = r.items.iter().filter(|i| ours(i)).map(|i| i.leaf).collect();
            leaves.sort_unstable();
            leaves.dedup();
            for leaf in leaves {
                if let Some(w) = nav_widget(leaf) {
                    // SAFETY: the owner thread; a live leaf's widget.
                    let lr = widget_rect(base, w);
                    if !map_item_is_map(&r.canvas, &lr) {
                        rects.push(share_of(&r.canvas, &lr));
                    }
                }
            }
            // Kept for the time the index has the focus (`map_index_frame`):
            // the items first, in the order of their rects.
            let kept: Vec<Item> = r.items.iter().filter(|i| ours(i)).copied().collect();
            map_keep_root(root, &kept, rects.clone());
            map_publish_side(root, rects);
        }
        let hit_item =
            ui_point(&r.canvas, pos).and_then(|p| r.items.iter().filter(|i| ours(i)).find(|i| contains(&i.rect, p)).copied());
        let hit = hit_item.map_or(0, |i| i.widget);
        let moves = MOVES.load(Ordering::Relaxed);
        let moved = moves != st.moves_seen;
        st.moves_seen = moves;
        let suspended = HOVER_SUSPENDED.load(Ordering::Relaxed);
        if moved
            && !suspended
            && let Some(item) = hit_item
            && item.widget != focus
        {
            let cause = if on_map { "hover on the map's side bar" } else { "hover" };
            // SAFETY: the owner thread; a live item of this look.
            if focus_native(base, st, r, &item, cause) {
                note_latency(now_us().saturating_sub(MOVE_US.load(Ordering::Relaxed)));
                if on_map {
                    MAP_SIDE_FOCUS.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        let focus = {
            // SAFETY: the owner thread (the focus after our change).
            let f = focused_widget(base, root);
            if f != 0 {
                st.last_focus = f;
                f
            } else {
                st.last_focus
            }
        };
        st.focus_logged = focus;
        // The item the cursor stands for: changes only on a real move (a list
        // that scrolls under a still mouse does not move the hover or the focus).
        if moved || suspended || !r.items.iter().any(|i| i.widget == st.pointer) {
            st.pointer = if suspended { 0 } else { hit };
        }
        let pointer = st.pointer;
        // Hover: only the pointer item (`0x2a2fb80`); every other item of the
        // screen read back hovered (`+0x1c0`) is turned off (recycled rows of a
        // scrolled list keep what they had).
        // Every row widget of the screen's lists, also the ones scrolled out or
        // recycled (a scrolled list keeps rows lit that our focusable items do not
        // list): the children of each leaf nav's widget.
        let mut rows: Vec<u64> = r.items.iter().map(|i| i.widget).collect();
        {
            let mut leaves: Vec<u64> = r.items.iter().map(|i| i.leaf).collect();
            leaves.sort_unstable();
            leaves.dedup();
            for leaf in leaves {
                if let Some(w) = nav_widget(leaf) {
                    // SAFETY: the owner thread; a live leaf's widget.
                    for c in widget_children(base, w) {
                        if !rows.contains(&c) {
                            rows.push(c);
                        }
                    }
                }
            }
        }
        let mut hover_fixed = 0usize;
        for &row in &rows {
            // SAFETY: the owner thread; live row widgets of this look.
            let Some(byte) = hover_byte(base, row) else {
                // Not of the class with the hover bytes: never touched.
                CLASS_SKIPS.fetch_add(1, Ordering::Relaxed);
                continue;
            };
            let on = byte != 0;
            if row == pointer {
                if !on {
                    // SAFETY: as above.
                    set_hovered(base, row, true);
                    HOVER_SETS.fetch_add(1, Ordering::Relaxed);
                }
            } else if on {
                // SAFETY: as above.
                set_hovered(base, row, false);
                hover_fixed += 1;
            }
        }
        st.hovered = pointer;
        // The focus visual: off while the pointer is on no item (mouse in use),
        // back when it returns onto that item or the keys take over. While the
        // mouse is in use, an item other than the focused one whose focus state
        // reads on gets the title's "lost the focus" (one highlight).
        // (Not on the world map: the mouse on the map is the map's, the side
        // bar keeps the focus visual the title gave it.)
        if !on_map && !suspended && pointer == 0 && st.dimmed == 0 && focus != 0 && r.items.iter().any(|i| i.widget == focus) {
            // SAFETY: the owner thread; a live item of this look.
            highlight(base, focus, false);
            st.dimmed = focus;
            DIMS.fetch_add(1, Ordering::Relaxed);
        } else if st.dimmed != 0 && (pointer != 0 || suspended) {
            let dimmed = st.dimmed;
            st.dimmed = 0;
            if dimmed == focus && r.items.iter().any(|i| i.widget == dimmed) {
                // SAFETY: as above.
                highlight(base, dimmed, true);
            }
        }
        // One focus visual, always (wheel and keys too): every row other than the
        // focused one that reads focused gets the title's "lost the focus"; the
        // focused row reads focused unless we dimmed it (mouse on no item). In a
        // scrolled list `0x232ed00` / the title's own moves leave the old row lit
        // (nativo10: lit_focus=5,6,7 after three wheel steps).
        let mut focus_fixed = 0usize;
        for &row in &rows {
            // SAFETY: the owner thread; live row widgets of this look.
            let (keeps, state, behaviour) = focus_state(base, row);
            if !keeps && behaviour == 0 {
                // Neither the widget class with the focus byte nor a focus behaviour: never touched.
                CLASS_SKIPS.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            let lit = state == 1;
            if row == focus {
                if !lit && st.dimmed == 0 {
                    // SAFETY: as above.
                    highlight(base, row, true);
                    focus_fixed += 1;
                }
            } else if lit {
                // SAFETY: as above.
                highlight(base, row, false);
                focus_fixed += 1;
            }
        }
        // What the frame decided, when it changes (limited), with every item read
        // back lit: focus state (+0x40 / widget +0x1c1), hover (+0x1c0, +0x41).
        let state = (hit, focus, st.hovered, st.dimmed);
        if state != st.cursor_logged || hover_fixed != 0 || focus_fixed != 0 {
            st.cursor_logged = state;
            static LINES: AtomicU32 = AtomicU32::new(0);
            if LINES.fetch_add(1, Ordering::Relaxed) < 400 {
                let index = |w: u64| r.items.iter().find(|i| i.widget == w).map_or(-1, |i| i.index as i64);
                let mut lit_focus = Vec::new();
                let mut lit_hover = Vec::new();
                for i in &r.items {
                    // SAFETY: the owner thread; reads of live items.
                    let (fs, (h1, h2)) = (focus_state(base, i.widget).1, hover_bytes(base, i.widget));
                    if fs == 1 {
                        lit_focus.push(i.index.to_string());
                    }
                    if h1 == 1 || h2 == 1 {
                        lit_hover.push(i.index.to_string());
                    }
                }
                tracing::info!(
                    under_mouse = index(hit),
                    pointer = index(pointer),
                    focused = index(focus),
                    hovered = index(st.hovered),
                    focus_visual_off = index(st.dimmed),
                    lit_focus = %lit_focus.join(","),
                    lit_hover = %lit_hover.join(","),
                    hover_fixed,
                    focus_fixed,
                    suspended,
                    thread,
                    "menu pointer: cursor (item indexes; lit_* = every item read back on; *_fixed = turned off by us this frame)"
                );
            }
        }
        // The tabs of this screen, from its widget tree (not from events).
        if st.tabs_root != root || now.saturating_sub(st.tabs_scan_us) > 250_000 {
            // SAFETY: the owner thread; the root's live widget tree.
            let tabs = scan_tabs(base, top_widget(r.widget));
            // The tab control: from the list's top widget, then from the tops of the
            // screen's hotkeys (Tab/Q live on the full-screen widget), until found;
            // the last one found is kept while it stays the control's.
            let mut origins = vec![top_widget(r.widget)];
            for (cell, seen) in HOT_LIVE.iter().zip(HOT_SEEN.iter()) {
                let h = cell.load(Ordering::Acquire);
                // Only hotkeys whose handler ran lately (as `log_hotkeys`).
                if h != 0
                    && now.saturating_sub(seen.load(Ordering::Relaxed)) <= 3_000_000
                    && is_behaviour(base, h, HOTKEY_VTABLE, HOTKEY_BYTES)
                    && let Some(w) = nav_widget(h)
                {
                    let t = top_widget(w);
                    if !origins.contains(&t) {
                        origins.push(t);
                    }
                }
            }
            let kept = st.tab_control != 0 && is_behaviour(base, st.tab_control, CONTROL_VTABLE, CONTROL_BYTES);
            let control = if kept {
                nav_widget(st.tab_control).map(|w| (st.tab_control, w))
            } else {
                // SAFETY: as above.
                origins.iter().find_map(|&o| scan_control(base, o))
            };
            // The Settings' tab bar: a `rage__fwuiTabHeaderControl` widget (kept while it stays one).
            let tab_header = if st.tab_header != 0 && is_tab_header(st.tab_header) && widget_visible(st.tab_header) {
                Some(st.tab_header)
            } else {
                origins.iter().find_map(|&o| scan_tab_header(o))
            };
            if tab_header.unwrap_or(0) != st.tab_header {
                static LINES: AtomicU32 = AtomicU32::new(0);
                if LINES.fetch_add(1, Ordering::Relaxed) < 40 {
                    let h = tab_header.unwrap_or(0);
                    // SAFETY: the owner thread; a header by its class (or 0: nothing read).
                    let (items, index, rect) = (tab_header_items(base, h), if h != 0 { rd::<i32>(h + HEADER_INDEX) } else { -1 }, widget_rect(base, h));
                    let list: Vec<String> = items.iter().map(|(i, w, r)| format!("{i}:{w:#x}@{r:?}")).collect();
                    tracing::info!(
                        root = format_args!("{root:#x}"),
                        header = format_args!("{h:#x}"),
                        index,
                        rect = ?rect,
                        tabs = items.len(),
                        list = %list.join(" "),
                        "menu pointer: tab bar (rage__fwuiTabHeaderControl) on screen: click = 0x2a2eb70(header, index)"
                    );
                }
            }
            st.tab_header = tab_header.unwrap_or(0);
            if st.tab_header != 0 {
                note_tab_bar(st.tab_header);
            }
            if control.is_none() && tab_header.is_none() && st.tabs_root != root {
                static LINES: AtomicU32 = AtomicU32::new(0);
                if LINES.fetch_add(1, Ordering::Relaxed) < 20 {
                    tracing::info!(
                        root = format_args!("{root:#x}"),
                        origins = origins.len(),
                        "menu pointer: no tab control nor tab bar in the widget trees looked at (list top + hotkeys' tops)"
                    );
                }
            }
            let (control_beh, headers) = match control {
                Some((c, w)) => {
                    // SAFETY: the owner thread; the live control (0x2d8 bytes).
                    let count = rd::<u32>(c + 0x288) as usize;
                    // SAFETY: as above.
                    (c, tab_headers(base, w, count.min(32)))
                }
                None => (0, Vec::new()),
            };
            if control_beh != st.tab_control || headers.len() != st.tab_headers.len() {
                static LINES: AtomicU32 = AtomicU32::new(0);
                if LINES.fetch_add(1, Ordering::Relaxed) < 40 {
                    // SAFETY: the owner thread; the live control.
                    let (index, count) = if control_beh != 0 {
                        (rd::<i32>(control_beh + 0x290), rd::<i32>(control_beh + 0x288))
                    } else {
                        (-1, -1)
                    };
                    let list: Vec<String> = headers
                        .iter()
                        // SAFETY: as above; live header widgets.
                        .map(|&w| format!("{:?}", widget_rect(base, w)))
                        .collect();
                    tracing::info!(
                        root = format_args!("{root:#x}"),
                        control = format_args!("{control_beh:#x}"),
                        index,
                        count,
                        headers = headers.len(),
                        rects = %list.join(" "),
                        "menu pointer: tab control on screen (headers = its widget level with `count` visible widgets, x order) [I]"
                    );
                }
            }
            st.tab_control = control_beh;
            st.tab_headers = headers;
            let changed = st.tabs_root != root || tabs.len() != st.tabs.len();
            st.tabs = tabs;
            st.tabs_root = root;
            st.tabs_scan_us = now;
            if changed {
                static LINES: AtomicU32 = AtomicU32::new(0);
                if LINES.fetch_add(1, Ordering::Relaxed) < 40 {
                    let list: Vec<String> = st
                        .tabs
                        .iter()
                        .take(16)
                        // SAFETY: the owner thread; live tab widgets.
                        .map(|&(t, w)| format!("{t:#x}@{:?}{}", widget_rect(base, w), if widget_visible(w) { "" } else { "(hidden)" }))
                        .collect();
                    tracing::info!(
                        root = format_args!("{root:#x}"),
                        tabs = st.tabs.len(),
                        list = %list.join(" "),
                        "menu pointer: tabs on screen: {} (tab selectables found in the screen's widget tree)",
                        st.tabs.len()
                    );
                }
            }
        }
        // Left click (noted by the window's thread), done here with the title's functions.
        let click_at = [f32::from_bits(CLICK_POS_X.load(Ordering::Relaxed)), f32::from_bits(CLICK_POS_Y.load(Ordering::Relaxed))];
        if CLICK_PENDING.load(Ordering::Relaxed) && !click_on_unfocused(click_at) && CLICK_PENDING.swap(false, Ordering::Relaxed) {
            let pos = [f32::from_bits(CLICK_POS_X.load(Ordering::Relaxed)), f32::from_bits(CLICK_POS_Y.load(Ordering::Relaxed))];
            let p = ui_point(&r.canvas, pos);
            let item = p.and_then(|p| r.items.iter().filter(|i| ours(i)).find(|i| contains(&i.rect, p)).copied());
            let tab = p.and_then(|p| tab_at(base, &st.tabs, p));
            // A header of the tab control: select that index the control's way.
            let header = p.and_then(|p| {
                st.tab_headers
                    .iter()
                    // SAFETY: the owner thread; live header widgets.
                    .position(|&w| contains(&widget_rect(base, w), p))
            });
            static LINES: AtomicU32 = AtomicU32::new(0);
            let log = LINES.fetch_add(1, Ordering::Relaxed) < 40;
            // The tab bar (`rage__fwuiTabHeaderControl`): a tab, or the arrows
            // beside it (on the world map it is the map frame's: `map_frame`).
            let bar_hit = p
                .filter(|_| item.is_none() && st.tab_header != 0 && !on_map)
                // SAFETY: the owner thread; the header checked by class inside.
                .and_then(|p| tab_header_hit(base, st.tab_header, p));
            if let Some(hit) = bar_hit {
                // SAFETY: the owner thread.
                let (from, to, done) = tab_header_select(base, st.tab_header, &hit);
                if done {
                    ACCEPTED.fetch_add(1, Ordering::Relaxed);
                }
                if log {
                    let what = match hit {
                        TabHit::Tab(_) => "tab",
                        TabHit::Prev => "previous arrow",
                        TabHit::Next => "next arrow",
                    };
                    tracing::info!(
                        header = format_args!("{:#x}", st.tab_header),
                        what,
                        from,
                        to,
                        done,
                        "menu pointer: click on the tab bar: 0x2a2eb70(header, index) (not done: same tab or a change running)"
                    );
                }
            } else if let Some(target) = header.filter(|_| item.is_none() && is_behaviour(base, st.tab_control, CONTROL_VTABLE, CONTROL_BYTES)) {
                let control = st.tab_control;
                type ApplyFn = unsafe extern "C" fn(u64, i32, u8);
                // SAFETY: the owner thread; the live control: what 0x232be00/0x232bdb0
                // do, with the clicked index instead of the next or previous one.
                let (from, to) = {
                    let from = rd::<i32>(control + 0x290);
                    let to = target as i32;
                    // SAFETY of the write (memcheck's contract): `control + 0x290` is
                    // the index field of the tab control this look found by its class
                    // (0x2d8 bytes), title memory no Rust value owns; the control is
                    // alive for the look (the title frees its screens on this, its UI
                    // thread); the title writes the index only on this thread, as LB/RB
                    // do; `to` is a header's index below the control's count, a value
                    // it stores there.
                    if from != to && crate::memcheck::write::<i32>((control + 0x290) as usize, to) {
                        std::mem::transmute::<usize, ApplyFn>(base + TAB_APPLY)(control, from, u8::from(to > from));
                    }
                    (from, rd::<i32>(control + 0x290))
                };
                ACCEPTED.fetch_add(1, Ordering::Relaxed);
                if log {
                    tracing::info!(
                        control = format_args!("{control:#x}"),
                        from,
                        to,
                        clicked = target,
                        "menu pointer: tab clicked: index {from} -> {to} (control +0x290 and 0x232be50, as LB/RB do)"
                    );
                }
            } else if let Some((tab_sel, tab_widget, rect)) = tab.filter(|_| item.is_none()) {
                // A tab: its selectable's activation (the same end, 0x2329e60, as its accept).
                // SAFETY: the owner thread; a live tab widget.
                let (sel, kind, first, second) = accept(base, tab_widget);
                ACCEPTED.fetch_add(1, Ordering::Relaxed);
                if log {
                    tracing::info!(
                        tab = format_args!("{tab_sel:#x}"),
                        widget = format_args!("{tab_widget:#x}"),
                        rect = ?rect,
                        behaviour = format_args!("{sel:#x}"),
                        kind,
                        result_click = first,
                        result_accept = second,
                        "menu pointer: click on a tab: its selectable activated (0x232cc00 -> 0x2329e60)"
                    );
                }
            } else if let Some(item) = item {
                let x = p.map_or(0.0, |p| p[0]);
                let y = p.map_or(0.0, |p| p[1]);
                // SAFETY: the owner thread; a live item.
                let ranged = behaviour_of(base, item.widget, RANGED_TYPE_ID);
                // SAFETY: as above.
                let (left, right, bar) = controls_of(base, &item);
                let in_rect = |r: Option<[f32; 4]>| r.is_some_and(|r| contains(&r, [x, y]) || (x >= r[0] && x < r[0] + r[2]));
                let arrow: Option<i8> = if in_rect(left) {
                    Some(-1)
                } else if in_rect(right) {
                    Some(1)
                } else {
                    None
                };
                let on_bar = ranged != 0 && in_rect(bar);
                if arrow.is_some() || on_bar {
                    if r.focused != item.widget {
                        // SAFETY: the owner thread.
                        focus_native(base, st, r, &item, "click");
                    }
                    let (how, result) = if let Some(dir) = arrow {
                        // SAFETY: as above: the item's adjustable handler, its left/right message.
                        match adjust(base, item.widget, dir) {
                            Some((_, res)) => (if dir < 0 { "arrow -1 (the adjustable's own handler, 0x2332a60)" } else { "arrow +1 (the adjustable's own handler, 0x2332a60)" }, res),
                            None => ("arrow: no adjustable handler on the item", 0),
                        }
                    } else {
                        let b = bar.unwrap_or(item.rect);
                        let t = ((x - b[0]) / b[2]).clamp(0.0, 1.0);
                        type SetFn = unsafe extern "C" fn(u64, f32);
                        // SAFETY: as above: the ranged behaviour of a live item.
                        std::mem::transmute::<usize, SetFn>(base + RANGED_SET)(ranged, t);
                        st.drag = Some((item.widget, ranged, b));
                        ("bar position (0x2336600); held = drag", 1)
                    };
                    VALUE_CHANGES.fetch_add(1, Ordering::Relaxed);
                    if log {
                        tracing::info!(
                            item = format_args!("{:#x}", item.widget),
                            how,
                            result,
                            left = ?left,
                            right = ?right,
                            bar = ?bar,
                            "menu pointer: click on a value control (its real rect)"
                        );
                    }
                } else if crate::keymaprow::desc_value()
                    && let Some((row, _)) = keymap_row_of(item.widget)
                {
                    // The row with its keys on the right: each key is an item.
                    if r.focused != item.widget {
                        // The owner thread.
                        focus_native(base, st, r, &item, "click on a mapping row (keys on the right)");
                    }
                    // The owner thread; a live item of this look.
                    let slot = keymap_slot_at(base, &item, x, Some("left click on a row of ours"));
                    let capturing = crate::keymapscreen::capturing();
                    let started = match slot {
                        Some(slot) => !capturing && crate::keymapscreen::click(row, slot),
                        None => {
                            crate::keymapscreen::hover_slot(row, Some(0));
                            false
                        }
                    };
                    if started {
                        ACCEPTED.fetch_add(1, Ordering::Relaxed);
                    }
                    if log {
                        tracing::info!(
                            item = format_args!("{:#x}", item.widget),
                            row,
                            x,
                            slot = ?slot.map(|s| s + 1),
                            capturing,
                            started,
                            "menu pointer: click on a key-mapping row: on a key = that key's \"press a key\"; on the name = focus only"
                        );
                    }
                } else if let Some((row, found_at)) = keymap_row_of(item.widget) {
                    // A row of the CONTROL SCHEME mapping list (`crate::keymapscreen`):
                    // the title's focus on it, then that page's own click (left half
                    // = key 1, right half = key 2) instead of the plain accept.
                    if r.focused != item.widget {
                        // The owner thread.
                        focus_native(base, st, r, &item, "click on a mapping row");
                    }
                    let fraction = if item.rect[2] > 0.0 { ((x - item.rect[0]) / item.rect[2]).clamp(0.0, 1.0) } else { 0.0 };
                    // The row is known by its own value: `click(row, slot)` is what
                    // `click_focused(fraction)` does for the focused row, without
                    // waiting for the page's next look to see the new focus.
                    let capturing = crate::keymapscreen::capturing();
                    let started = !capturing && crate::keymapscreen::click(row, crate::keymapscreen::slot_at(fraction));
                    if started {
                        ACCEPTED.fetch_add(1, Ordering::Relaxed);
                    }
                    if log {
                        tracing::info!(
                            item = format_args!("{:#x}", item.widget),
                            index = item.index,
                            row,
                            found_at = format_args!("{found_at:#x}"),
                            fraction,
                            slot = crate::keymapscreen::slot_at(fraction) + 1,
                            capturing,
                            started,
                            "menu pointer: click on a key-mapping row: focus natively, then keymapscreen::click (left half = key 1, right half = key 2)"
                        );
                    }
                } else if !on_map && crate::keymapscreen::page_shown() {
                    // The keyboard page (any layout, any stage) but no row of ours
                    // found behind the item: the title's focus on it, then the
                    // page's own click on the row the focus lands on (its next
                    // update), instead of an accept the row does not take.
                    let already_focused = r.focused == item.widget;
                    if !already_focused {
                        // The owner thread.
                        focus_native(base, st, r, &item, "click on the keyboard page");
                    }
                    let mut fraction = if item.rect[2] > 0.0 { ((x - item.rect[0]) / item.rect[2]).clamp(0.0, 1.0) } else { 0.0 };
                    // The keys on the right: the key under the cursor (on the
                    // name: focus only, no "press a key").
                    let keys_slot = if crate::keymaprow::desc_value() {
                        // The owner thread; a live item of this look.
                        Some(keymap_slot_at(base, &item, x, Some("left click, row found by the focus")))
                    } else {
                        None
                    };
                    if let Some(Some(s)) = keys_slot {
                        fraction = if s == 0 { 0.0 } else { 1.0 };
                    }
                    let capturing = crate::keymapscreen::capturing();
                    if !capturing && keys_slot != Some(None) {
                        crate::keymapscreen::click_after_focus(fraction, false, already_focused);
                    }
                    keymap_page_miss(item.widget, "left click");
                    if log {
                        tracing::info!(
                            item = format_args!("{:#x}", item.widget),
                            index = item.index,
                            fraction,
                            capturing,
                            "menu pointer: click on the keyboard page, no row found behind the item: focus natively, then the page clicks the row the focus lands on"
                        );
                    }
                } else if on_map {
                    // The map's side bar: the click puts the title's focus on the
                    // item (its focus event is what the map's script answers:
                    // the blade opens, the blip is shown). The press itself is
                    // the map's (`crate::mapmouse` turns a click into the map's
                    // accept on release): accepting here too would do it twice.
                    // SAFETY: the owner thread.
                    let ok = r.focused == item.widget || focus_native(base, st, r, &item, "click on the map's side bar");
                    if ok {
                        MAP_SIDE_FOCUS.fetch_add(1, Ordering::Relaxed);
                        // Then the D-pad right's `MenuOption` to the `drillIn`
                        // hotkey (opens the item), once the map's script has
                        // turned that hotkey on for the focused item.
                        *lock(&DRILL_PENDING) = Some((item.widget, now_us()));
                    }
                    if log {
                        tracing::info!(
                            item = format_args!("{:#x}", item.widget),
                            index = item.index,
                            leaf = format_args!("{:#x}", item.leaf),
                            focused = ok,
                            "menu pointer: map: click on a side-bar item: focus put on it natively (0x232e8a0/0x232ed00), then MenuOption to the drillIn hotkey"
                        );
                    }
                } else {
                    if r.focused != item.widget {
                        // SAFETY: the owner thread.
                        focus_native(base, st, r, &item, "click");
                    }
                    // The accept: the item's selectable gets the message its own
                    // handler waits for (`+0x98`), as from the pad's A: it sends its
                    // configured message (`+0xa0`) and activates with flags 8.
                    // SAFETY: as above.
                    let (sel, sel_kind) = selectable_of(base, item.widget);
                    // SAFETY: checked reads.
                    let sel_message = if sel != 0 { rd::<u32>(sel + 0x98) } else { 0 };
                    // SAFETY: as above; the selectable's handler, if known.
                    let handed = if sel != 0 { hand_message(base, sel, rd::<u32>(sel + 0x98), 0) } else { None };
                    // No selectable on the item: the pad's A goes to the screen's
                    // hotkey that waits for Accept (ui-trace-completo trecho 12,
                    // q33408: `ForwardTransitionHotkey` on `SUB_GridInfo`,
                    // result 2, opens the Progress grid's category).
                    let screen_accept = if sel == 0 {
                        // SAFETY: the owner thread; checked reads, a validated hotkey's own handler.
                        screen_accept_hotkey(base, item.widget).map(|h| {
                            let r = hand_message(base, h, type_id_at(ACCEPT_TYPE_ID), 0);
                            (h, r)
                        })
                    } else {
                        None
                    };
                    if let Some((h, r)) = screen_accept {
                        static SLINES: AtomicU32 = AtomicU32::new(0);
                        if SLINES.fetch_add(1, Ordering::Relaxed) < 40 {
                            // SAFETY: a checked read inside a validated hotkey.
                            let name = rd::<u32>(h + HOTKEY_NAME);
                            tracing::info!(
                                item = format_args!("{:#x}", item.widget),
                                index = item.index,
                                hotkey = format_args!("{h:#x}"),
                                hotkey_name = format_args!("{name:08x}"),
                                handled = ?r,
                                "menu pointer: click on an item without a selectable: Accept to the screen's hotkey that waits for it (its own handler, slot 21), as the pad's A"
                            );
                        }
                    }
                    let fallback = if (handed.is_none() || handed == Some(0)) && !screen_accept.is_some_and(|(_, r)| r == Some(2)) {
                        // SAFETY: as above.
                        Some(accept_with(base, item.widget, 8))
                    } else {
                        None
                    };
                    ACCEPTED.fetch_add(1, Ordering::Relaxed);
                    if log {
                        tracing::info!(
                            item = format_args!("{:#x}", item.widget),
                            index = item.index,
                            behaviour = format_args!("{sel:#x}"),
                            behaviour_kind = sel_kind,
                            message = format_args!("{sel_message:#x}"),
                            handled = ?handed,
                            fallback_activation = ?fallback.map(|f| (f.2, f.3)),
                            "menu pointer: click on an item: accepted by its own handler (the pad A's message, slot 21)"
                        );
                    }
                }
            } else {
                OUTSIDE.fetch_add(1, Ordering::Relaxed);
                if log {
                    tracing::info!(x = pos[0], y = pos[1], ui_point = ?p, "menu pointer: click outside the items and tabs: nothing done");
                }
            }
        }
        // Drag: the button held after a click on a bar sets the value by position each frame.
        if let Some((widget, ranged, bar)) = st.drag {
            // The ranged behaviour is asked for again each frame (still that item's).
            if !BUTTON_HELD.load(Ordering::Relaxed)
                || !r.items.iter().any(|i| i.widget == widget)
                // SAFETY: the owner thread; checked reads.
                || behaviour_of(base, widget, RANGED_TYPE_ID) != ranged
            {
                st.drag = None;
            } else if let Some(p) = ui_point(&r.canvas, pos) {
                let t = ((p[0] - bar[0]) / bar[2]).clamp(0.0, 1.0);
                if (t - st.drag_t).abs() > 1e-4 {
                    st.drag_t = t;
                    type SetFn = unsafe extern "C" fn(u64, f32);
                    // SAFETY: the owner thread; the ranged behaviour of a live item.
                    std::mem::transmute::<usize, SetFn>(base + RANGED_SET)(ranged, t);
                    VALUE_CHANGES.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        // Right click: on a key-mapping row that slot is cleared (left half = key
        // 1, right half = key 2); anywhere else nothing (Esc goes back).
        if RCLICK_PENDING.swap(false, Ordering::Relaxed) && !crate::keymapscreen::capturing() {
            let pos = [f32::from_bits(RCLICK_POS_X.load(Ordering::Relaxed)), f32::from_bits(RCLICK_POS_Y.load(Ordering::Relaxed))];
            let p = ui_point(&r.canvas, pos);
            let item = p.and_then(|p| r.items.iter().find(|i| ours(i) && contains(&i.rect, p)).copied());
            if let (Some(p), Some(item)) = (p, item)
                && crate::keymaprow::desc_value()
                && let Some((row, _)) = keymap_row_of(item.widget)
            {
                // The keys on the right: the key under the cursor is cleared;
                // on the name nothing.
                if r.focused != item.widget {
                    // The owner thread; a live item of this look.
                    focus_native(base, st, r, &item, "right click on a mapping row (keys on the right)");
                }
                let slot = keymap_slot_at(base, &item, p[0], Some("right click on a row of ours"));
                let cleared = slot.is_some_and(|s| crate::keymapscreen::clear_click(row, s));
                tracing::info!(row, slot = ?slot.map(|s| s + 1), cleared, "menu pointer: right click on a key-mapping row: the key under the cursor cleared");
            } else if let (Some(p), Some(item)) = (p, item)
                && crate::keymapscreen::page_shown()
                && keymap_row_of(item.widget).is_none()
            {
                // The keyboard page without a row found behind the item: focus,
                // then the page clears that key on the row the focus lands on.
                let already_focused = r.focused == item.widget;
                if !already_focused {
                    // The owner thread; a live item of this look.
                    focus_native(base, st, r, &item, "right click on the keyboard page");
                }
                let mut fraction = if item.rect[2] > 0.0 { ((p[0] - item.rect[0]) / item.rect[2]).clamp(0.0, 1.0) } else { 0.0 };
                let keys_slot = if crate::keymaprow::desc_value() {
                    Some(keymap_slot_at(base, &item, p[0], Some("right click, row found by the focus")))
                } else {
                    None
                };
                if let Some(Some(s)) = keys_slot {
                    fraction = if s == 0 { 0.0 } else { 1.0 };
                }
                if keys_slot != Some(None) {
                    crate::keymapscreen::click_after_focus(fraction, true, already_focused);
                }
                keymap_page_miss(item.widget, "right click");
            } else if let (Some(p), Some(item)) = (p, item)
                && let Some((row, found_at)) = keymap_row_of(item.widget)
            {
                if r.focused != item.widget {
                    // The owner thread; a live item of this look.
                    focus_native(base, st, r, &item, "right click on a mapping row");
                }
                let fraction = if item.rect[2] > 0.0 { ((p[0] - item.rect[0]) / item.rect[2]).clamp(0.0, 1.0) } else { 0.0 };
                let slot = crate::keymapscreen::slot_at(fraction);
                let cleared = crate::keymapscreen::clear_click(row, slot);
                static RLINES: AtomicU32 = AtomicU32::new(0);
                if RLINES.fetch_add(1, Ordering::Relaxed) < 40 {
                    tracing::info!(
                        item = format_args!("{:#x}", item.widget),
                        index = item.index,
                        row,
                        found_at = format_args!("{found_at:#x}"),
                        fraction,
                        slot = slot + 1,
                        cleared,
                        "menu pointer: right click on a key-mapping row: focus natively, then keymapscreen::clear_click: slot cleared (left half = key 1, right half = key 2)"
                    );
                }
            }
        }
        // Wheel over the tab bar: previous / next tab, the control's own LB/RB.
        let wheel_peek = WHEEL_STEPS.load(Ordering::Relaxed);
        if wheel_peek != 0 && is_behaviour(base, st.tab_control, CONTROL_VTABLE, CONTROL_BYTES) {
            // SAFETY: the owner thread; the live control.
            let over = nav_widget(st.tab_control).map(|w| widget_rect(base, w));
            if let (Some(bar_rect), Some(p)) = (over, ui_point(&r.canvas, pos))
                && contains(&bar_rect, p)
            {
                let wheel = WHEEL_STEPS.swap(0, Ordering::Relaxed);
                type StepFn = unsafe extern "C" fn(u64) -> u8;
                let f = if wheel > 0 { TAB_PREV } else { TAB_NEXT };
                for _ in 0..wheel.unsigned_abs().min(4) {
                    // SAFETY: the owner thread; the live control.
                    std::mem::transmute::<usize, StepFn>(base + f)(st.tab_control);
                }
                static LINES: AtomicU32 = AtomicU32::new(0);
                if LINES.fetch_add(1, Ordering::Relaxed) < 20 {
                    // SAFETY: as above.
                    let index = rd::<i32>(st.tab_control + 0x290);
                    tracing::info!(wheel, index, "menu pointer: wheel over the tab bar: the control's previous/next (0x232be00/0x232bdb0)");
                }
            }
        }
        // Wheel over the Settings' tab bar: previous / next tab (one per notch
        // batch; a change running takes no other, as with LB/RB).
        if WHEEL_STEPS.load(Ordering::Relaxed) != 0 && st.tab_header != 0 && is_tab_header(st.tab_header) {
            // SAFETY: the owner thread; a header by its class.
            let bar = widget_rect(base, st.tab_header);
            if let Some(p) = ui_point(&r.canvas, pos)
                && contains(&bar, p)
            {
                let wheel = WHEEL_STEPS.swap(0, Ordering::Relaxed);
                let hit = if wheel > 0 { TabHit::Prev } else { TabHit::Next };
                // SAFETY: the owner thread.
                let (from, to, done) = tab_header_select(base, st.tab_header, &hit);
                static LINES: AtomicU32 = AtomicU32::new(0);
                if LINES.fetch_add(1, Ordering::Relaxed) < 20 {
                    tracing::info!(wheel, from, to, done, "menu pointer: wheel over the tab bar: 0x2a2ead0/0x2a2ea40 then 0x2a2eb70");
                }
            }
        }
        // Wheel: the title's D-pad step per notch in the focused list (the list
        // scrolls with its focus, as with the pad; the PC build's `4df358` calls its
        // nav step the same way). The focused item's leaf; no focused item
        // known: the root (the step goes down the focused branch itself).
        let wheel = WHEEL_STEPS.swap(0, Ordering::Relaxed);
        // The user's choice A: over a panel that the right stick scrolls
        // (`uiScreenSecondaryScrollBehavior`: the Log's `SV_Brief`, the info
        // panels) and not over a list's item, the wheel is that stick: the
        // panel's own handler gets `AnalogMoveSecondary` {0, dy} (`0x232d0d0` ->
        // `0x232d1c0` -> `0x232d230`; the focus is not touched). Elsewhere the
        // lists step as below.
        if wheel != 0
            && hit == 0
            && !on_map
            && SECONDARY_SCROLL_OK.load(Ordering::Relaxed)
            && let Some(p) = ui_point(&r.canvas, pos)
            // SAFETY: the owner thread (the frame look); the calls' bytes matched at install.
            && let Some((panel, widget, rect)) = secondary_scroll_at(base, top_widget(r.widget), p)
        {
            // Wheel up = the content back (as the pad's up: negative).
            let dy = -(wheel as f32) * WHEEL_PANEL_STICK;
            let wanted = type_id_at(ANALOG_SECONDARY_TYPE_ID);
            // SAFETY: the owner thread; a live behaviour found this look.
            let result = hand_message_with(base, panel, wanted, 0, Some([0.0, dy]));
            WHEEL_PANEL_SCROLLS.fetch_add(u64::from(result == Some(2)), Ordering::Relaxed);
            static PANEL_LINES: AtomicU32 = AtomicU32::new(0);
            if PANEL_LINES.fetch_add(1, Ordering::Relaxed) < 40 {
                tracing::info!(
                    wheel,
                    panel = format_args!("{panel:#x}"),
                    widget = format_args!("{widget:#x}"),
                    rect = ?rect,
                    dy,
                    result = ?result,
                    focused = format_args!("{focus:#x}"),
                    "menu pointer: wheel over a panel: AnalogMoveSecondary {{0, dy}} to its uiScreenSecondaryScrollBehavior (0x232d0d0, the right stick's path; result 0 = not handled, 1 = at its end, 2 = scrolled); the focus is not moved"
                );
            }
            return;
        }
        if wheel != 0 {
            let leaf = r.items.iter().find(|i| i.widget == focus).map_or(r.nav, |i| i.leaf);
            // SAFETY: the owner thread; a nav of this look (checked again in the reads).
            let (column, row, index_before) =
                (rd::<i32>(leaf + NAV_GRID), rd::<i32>(leaf + NAV_GRID + 4), rd::<i32>(leaf + NAV_FOCUS_INDEX));
            let (dx, dy) = wheel_direction(column, row, wheel > 0);
            let mut moved = 0u32;
            let mut last = 0u32;
            for _ in 0..wheel.unsigned_abs() {
                // SAFETY: the owner thread (the frame look); the step's bytes and message class matched at install.
                last = nav_step(base, leaf, dx, dy);
                if last != 2 {
                    break;
                }
                moved += 1;
            }
            WHEEL_LIST_STEPS.fetch_add(u64::from(moved), Ordering::Relaxed);
            if moved == 0 {
                WHEEL_LIST_ENDS.fetch_add(1, Ordering::Relaxed);
            }
            static LINES: AtomicU32 = AtomicU32::new(0);
            if LINES.fetch_add(1, Ordering::Relaxed) < 40 {
                // SAFETY: as above.
                let (index_after, focused_after) = (rd::<i32>(leaf + NAV_FOCUS_INDEX), focused_widget(base, r.nav));
                tracing::info!(
                    wheel,
                    leaf = format_args!("{leaf:#x}"),
                    grid = format_args!("{column},{row}"),
                    dx,
                    dy,
                    moved,
                    last_result = last,
                    index_before,
                    index_after,
                    focused_before = format_args!("{focus:#x}"),
                    focused_after = format_args!("{focused_after:#x}"),
                    "menu pointer: wheel: the D-pad's step in the focused list (0x232fe90, message 0x63179f0 {{dx, dy}}; 2 = moved, the list scrolls with it)"
                );
            }
        }
    }
}

/// Live tab selectables (noted by their event handler; the dumps log their rects).
static TAB_LIVE: [AtomicU64; 32] = [const { AtomicU64::new(0) }; 32];

unsafe extern "C" fn on_tab(id: u32, this: u64) {
    if id == 0 {
        for cell in &TAB_LIVE {
            let _ = cell.compare_exchange(this, 0, Ordering::AcqRel, Ordering::Relaxed);
        }
        return;
    }
    if TAB_LIVE.iter().any(|c| c.load(Ordering::Relaxed) == this) {
        return;
    }
    for cell in &TAB_LIVE {
        if cell.compare_exchange(0, this, Ordering::AcqRel, Ordering::Relaxed).is_ok() {
            return;
        }
    }
}

static FRAME_UPDATES: AtomicU64 = AtomicU64::new(0);
static LAST_FRAME_US: AtomicU64 = AtomicU64::new(0);
static LAST_FRAME_THREAD: AtomicU32 = AtomicU32::new(0);
static FRAME_DRAIN_AFTER: AtomicUsize = AtomicUsize::new(0);
/// The skeleton's UI update (`0x31f560`) ran last at (us; 0: never).
static LAST_SKELETON_US: AtomicU64 = AtomicU64::new(0);
/// The UI manager's update (`0xcab0f0`): its after-drain stub, the looks it
/// ran, the ones skipped (the skeleton's update ran; another thread).
static MANAGER_DRAIN_AFTER: AtomicUsize = AtomicUsize::new(0);
static MANAGER_UPDATES: AtomicU64 = AtomicU64::new(0);
static MANAGER_SKIPPED: AtomicU64 = AtomicU64::new(0);
static MANAGER_OTHER_THREAD: AtomicU64 = AtomicU64::new(0);
/// The thread the navigations' event handler (slot 8) ran on last.
static NAV_EVENT_THREAD: AtomicU32 = AtomicU32::new(0);
static NAV_SAME_THREAD: AtomicU64 = AtomicU64::new(0);
static NAV_OTHER_THREAD: AtomicU64 = AtomicU64::new(0);
static FRAME_THREADS: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];

/// The UI's per-frame update ran in the last half second.
fn frame_live() -> bool {
    let last = LAST_FRAME_US.load(Ordering::Relaxed);
    last != 0 && now_us().saturating_sub(last) < 500_000
}

/// Before `call 0x31f670` in `0x31f560`: its return goes through our stub.
unsafe extern "C" fn drain_before(regs: *mut callhook::Regs) {
    // SAFETY: `regs` is `callhook`'s saved registers and return slot on this thread's stack, for
    // this call.
    unsafe {
        let after = FRAME_DRAIN_AFTER.load(Ordering::Relaxed);
        if after == 0 {
            return;
        }
        // SAFETY: `callhook`'s saved registers and stack return slot.
        let regs = &mut *regs;
        DRAIN_CALLS.with(|c| c.borrow_mut().push(regs.ret));
        regs.ret = after as u64;
    }
}

/// `0x31f670` returned inside `0x31f560`: the UI's owner thread, its data
/// store locked, its message queue drained. The cursor update runs here.
unsafe extern "C" fn drain_after(_rax: u64, slot: *mut u64) {
    // SAFETY: `slot` is the stub's return-address slot on this thread's stack, for this call.
    unsafe {
        let Some(ret) = DRAIN_CALLS.with(|c| c.borrow_mut().pop()) else {
            std::process::abort();
        };
        // SAFETY: the stub's return-address slot on the stack.
        *slot = ret;
        let base = BASE.load(Ordering::Acquire);
        if base == 0 {
            return;
        }
        LAST_SKELETON_US.store(now_us().max(1), Ordering::Relaxed);
        let _ = std::panic::catch_unwind(|| {
            // SAFETY: the UI's per-frame update, after its queue drain.
            frame_update(base);
        });
    }
}

/// Before `call 0x31f670` in the UI manager's update `0xcab0f0`.
unsafe extern "C" fn manager_drain_before(regs: *mut callhook::Regs) {
    // SAFETY: `regs` is `callhook`'s saved registers and return slot on this thread's stack, for
    // this call.
    unsafe {
        let after = MANAGER_DRAIN_AFTER.load(Ordering::Relaxed);
        if after == 0 {
            return;
        }
        // SAFETY: `callhook`'s saved registers and stack return slot.
        let regs = &mut *regs;
        DRAIN_CALLS.with(|c| c.borrow_mut().push(regs.ret));
        regs.ret = after as u64;
    }
}

/// `0x31f670` returned inside the UI manager's update: the manager's lock is
/// held and its queue drained (the screens got their messages). The looks run
/// here only where the skeleton's `0x31f560` does not run (none in the last
/// 0.5 s) and only on the thread the navigations' events come on.
unsafe extern "C" fn manager_drain_after(_rax: u64, slot: *mut u64) {
    // SAFETY: `slot` is the stub's return-address slot on this thread's stack, for this call.
    unsafe {
        let Some(ret) = DRAIN_CALLS.with(|c| c.borrow_mut().pop()) else {
            std::process::abort();
        };
        // SAFETY: the stub's return-address slot on the stack.
        *slot = ret;
        let base = BASE.load(Ordering::Acquire);
        if base == 0 {
            return;
        }
        let last = LAST_SKELETON_US.load(Ordering::Relaxed);
        if last != 0 && now_us().saturating_sub(last) < 500_000 {
            MANAGER_SKIPPED.fetch_add(1, Ordering::Relaxed);
            return;
        }
        // SAFETY: a plain thread query.
        let thread = windows_sys::Win32::System::Threading::GetCurrentThreadId();
        let nav_thread = NAV_EVENT_THREAD.load(Ordering::Relaxed);
        if nav_thread != thread {
            MANAGER_OTHER_THREAD.fetch_add(1, Ordering::Relaxed);
            static LOGGED: AtomicBool = AtomicBool::new(false);
            if nav_thread != 0 && !LOGGED.swap(true, Ordering::Relaxed) {
                tracing::info!(
                    thread,
                    nav_thread,
                    "menu pointer: the UI manager's update (0xcab0f0) ran on another thread than the navigations' events: no look from it there"
                );
            }
            return;
        }
        if MANAGER_UPDATES.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::info!(
                thread,
                frame = larp_gpu::frame::current(),
                "menu pointer: the UI manager's update (0xcab0f0, after its queue drain) runs the looks on this thread (the skeleton's 0x31f560 does not run on this screen)"
            );
        }
        let _ = std::panic::catch_unwind(|| {
            // SAFETY: the UI manager's update, after its queue drain, on the navigations' thread.
            frame_update(base);
        });
    }
}

/// # Safety
/// From [`drain_after`] only.
unsafe fn frame_update(base: usize) {
    // SAFETY: every address here is a navigation our vtable thunks noted, the map's cursor
    // behaviour, the widgets read out of them, or an image global; inside the UI's per-frame
    // update (owner thread, data store locked), or inside the UI manager's update (its lock held,
    // the thread the navigations' events come on).
    unsafe {
        let _timed = crate::memcheck::timed(crate::memcheck::Hook::MenuPointer);
        let now = now_us();
        FRAME_UPDATES.fetch_add(1, Ordering::Relaxed);
        LAST_FRAME_US.store(now, Ordering::Relaxed);
        // SAFETY: a plain thread query.
        let thread = windows_sys::Win32::System::Threading::GetCurrentThreadId();
        LAST_FRAME_THREAD.store(thread, Ordering::Relaxed);
        for cell in &FRAME_THREADS {
            let v = cell.load(Ordering::Relaxed);
            if v == thread {
                break;
            }
            if v == 0 && cell.compare_exchange(0, thread, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
                // SAFETY: a global pointer of the image; the owner object's `+8`.
                let (owner_obj, owner) = {
                    let obj = ((base + UI_OWNER) as *const u64).read_unaligned();
                    (obj, if ptr_ok(obj) { rd::<u64>(obj + 8) } else { 0 })
                };
                tracing::info!(
                    thread,
                    owner_obj = format_args!("{owner_obj:#x}"),
                    owner = format_args!("{owner:#x}"),
                    frame = larp_gpu::frame::current(),
                    "menu pointer: the UI's per-frame update (0x31f560, or 0xcab0f0 where that does not run; after the queue drain) runs on this thread"
                );
                break;
            }
        }
        if IN_TICK.with(Cell::get) {
            return;
        }
        let mut st = match STATE.try_lock() {
            Ok(st) => st,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                BUSY.fetch_add(1, Ordering::Relaxed);
                return;
            }
        };
        // The screens on now: the roots of the navs the title made (and, with
        // the world map open, the map screen's own, found from its tree).
        let mut roots_seen: Vec<u64> = Vec::new();
        if map_on() {
            // SAFETY: the UI's owner thread with its store locked.
            roots_seen = map_frame(base);
            if menu_on() {
                // SAFETY: as above.
                map_index_frame(base, &mut st);
            }
        } else if lock(&MAP_UI).at_us != 0 {
            *lock(&MAP_UI) = MapUi {
                header: [f32::NAN; 4],
                side: Vec::new(),
                at_us: 0,
            };
            map_index_forget();
        }
        for cell in &LIVE {
            let nav = cell.load(Ordering::Acquire);
            if nav == 0 {
                continue;
            }
            if let Some(root) = root_of(base, nav)
                && !roots_seen.contains(&root)
            {
                roots_seen.push(root);
            }
        }
        IN_TICK.with(|c| c.set(true));
        FROM_FRAME.with(|c| c.set(true));
        if menu_on() {
            // SAFETY: the UI's owner thread with its store locked.
            tab_page_frame(base);
            // SAFETY: as above.
            tab_bar_frame(base, &roots_seen);
        }
        for root in roots_seen {
            // SAFETY: the UI's owner thread with its store locked; every call's bytes matched at install.
            tick(base, &mut st, root, thread);
        }
        FROM_FRAME.with(|c| c.set(false));
        IN_TICK.with(|c| c.set(false));
        drop(st);
        summary();
    }
}

/// The threads looks ran on (the first few are logged once each).
static TICK_THREADS: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];
static TICK_THREADS_WINDOW: AtomicU64 = AtomicU64::new(0);
static FOCUS_TICKS: AtomicU64 = AtomicU64::new(0);
static BUSY: AtomicU64 = AtomicU64::new(0);
static LAST_SUMMARY_FRAME: AtomicU64 = AtomicU64::new(0);

fn note_tick_thread(thread: u32) {
    for (i, cell) in TICK_THREADS.iter().enumerate() {
        let v = cell.load(Ordering::Relaxed);
        if v == thread {
            TICK_THREADS_WINDOW.fetch_or(1 << i, Ordering::Relaxed);
            return;
        }
        if v == 0 && cell.compare_exchange(0, thread, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
            TICK_THREADS_WINDOW.fetch_or(1 << i, Ordering::Relaxed);
            tracing::info!(thread, "menu pointer: a look at the menu ran on this thread (the navigation's own call)");
            return;
        }
    }
}

fn summary() {
    let now = now_us();
    let next = NEXT_SUMMARY_US.load(Ordering::Relaxed);
    if next == 0 {
        let _ = NEXT_SUMMARY_US.compare_exchange(0, now + SUMMARY_EVERY_US, Ordering::Relaxed, Ordering::Relaxed);
        return;
    }
    if now < next
        || NEXT_SUMMARY_US
            .compare_exchange(next, now + SUMMARY_EVERY_US, Ordering::Relaxed, Ordering::Relaxed)
            .is_err()
    {
        return;
    }
    let ticks = TICKS.swap(0, Ordering::Relaxed);
    let frame = larp_gpu::frame::current();
    let frames = frame.saturating_sub(LAST_SUMMARY_FRAME.swap(frame, Ordering::Relaxed));
    let calls: Vec<String> = NAV_SLOTS
        .iter()
        .zip(SLOT_CALLS.iter())
        .map(|(&(slot, _), c)| format!("{slot}={}", c.swap(0, Ordering::Relaxed)))
        .collect();
    let live = LIVE
        .iter()
        .zip(LIVE_SEEN.iter())
        .filter(|(c, s)| c.load(Ordering::Relaxed) != 0 && now.saturating_sub(s.load(Ordering::Relaxed)) <= LIVE_FRESH_US)
        .count();
    let window = TICK_THREADS_WINDOW.swap(0, Ordering::Relaxed);
    let threads: Vec<String> = (0..8)
        .filter(|i| window & (1 << i) != 0)
        .map(|i| TICK_THREADS[i].load(Ordering::Relaxed).to_string())
        .collect();
    if ticks == 0 && !menu_shown() {
        return;
    }
    tracing::info!(
        frame,
        frames,
        mode = ?*MODE,
        menu_on = menu_on(),
        ticks,
        focus_ticks = FOCUS_TICKS.swap(0, Ordering::Relaxed),
        tick_threads = %threads.join(","),
        busy_skips = BUSY.swap(0, Ordering::Relaxed),
        slot_calls = %calls.join(" "),
        live_navs = live,
        frame_updates = FRAME_UPDATES.swap(0, Ordering::Relaxed),
        frame_thread = LAST_FRAME_THREAD.load(Ordering::Relaxed),
        frame_updates_mgr = MANAGER_UPDATES.swap(0, Ordering::Relaxed),
        mgr_skipped = MANAGER_SKIPPED.swap(0, Ordering::Relaxed),
        mgr_other_thread = MANAGER_OTHER_THREAD.swap(0, Ordering::Relaxed),
        nav_events_on_frame_thread = NAV_SAME_THREAD.swap(0, Ordering::Relaxed),
        nav_events_on_other_threads = NAV_OTHER_THREAD.swap(0, Ordering::Relaxed),
        hover_sets = HOVER_SETS.swap(0, Ordering::Relaxed),
        skipped_by_class = CLASS_SKIPS.swap(0, Ordering::Relaxed),
        unreadable_reads = UNREADABLE.swap(0, Ordering::Relaxed),
        not_widgets = NOT_WIDGET.swap(0, Ordering::Relaxed),
        bad_behaviour_lists = BAD_BEHAVIOURS.swap(0, Ordering::Relaxed),
        tab_bar_selects = TAB_SELECTS.swap(0, Ordering::Relaxed),
        native_focus = NATIVE_FOCUS.swap(0, Ordering::Relaxed),
        native_refused = NATIVE_REFUSED.swap(0, Ordering::Relaxed),
        cross_refused_before_drop = CROSS_REFUSED_EARLY.swap(0, Ordering::Relaxed),
        cross_focus_given_back = CROSS_GIVEN_BACK.swap(0, Ordering::Relaxed),
        cross_other_context_skipped = CROSS_NOT_SAME_CONTEXT.swap(0, Ordering::Relaxed),
        wheel_panel_scrolls = WHEEL_PANEL_SCROLLS.swap(0, Ordering::Relaxed),
        branch_drops = BRANCH_DROPS.swap(0, Ordering::Relaxed),
        hover_latency_ms = %{
            let (p50, p95, n) = take_latency();
            format!("p50={p50} p95={p95} n={n}")
        },
        highlight_off = DIMS.swap(0, Ordering::Relaxed),
        accepted = ACCEPTED.swap(0, Ordering::Relaxed),
        value_changes = VALUE_CHANGES.swap(0, Ordering::Relaxed),
        clicks_outside = OUTSIDE.swap(0, Ordering::Relaxed),
        wheel_steps = WHEELS.swap(0, Ordering::Relaxed),
        wheel_list_steps = WHEEL_LIST_STEPS.swap(0, Ordering::Relaxed),
        wheel_list_ends = WHEEL_LIST_ENDS.swap(0, Ordering::Relaxed),
        "menu pointer: the last ~5 s"
    );
    let (map_tabs, map_side) = (MAP_TAB_CLICKS.swap(0, Ordering::Relaxed), MAP_SIDE_FOCUS.swap(0, Ordering::Relaxed));
    if map_on() || map_tabs != 0 || map_side != 0 {
        let ui = lock(&MAP_UI);
        tracing::info!(
            map_on = map_on(),
            tab_bar = ?ui.header,
            side_rects = ui.side.len(),
            tab_clicks = map_tabs,
            side_focus_moves = map_side,
            drill_ins = DRILLS.swap(0, Ordering::Relaxed),
            tab_bar_known = format_args!("{:#x}", lock(&TAB_BAR).0),
            "menu pointer: map: the last ~5 s (tab bar and side-bar rects as shares of the window)"
        );
    }
}

/// Live `uiScreenHotkeyBehavior`s (the tabs' LB/RB are candidates), noted
/// by their event handler; logged with their widget's rect in the dumps.
static HOT_LIVE: [AtomicU64; 32] = [const { AtomicU64::new(0) }; 32];
static HOT_SEEN: [AtomicU64; 32] = [const { AtomicU64::new(0) }; 32];

unsafe extern "C" fn on_hotkey(id: u32, this: u64) {
    let now = now_us();
    if id == 0 {
        for cell in &HOT_LIVE {
            let _ = cell.compare_exchange(this, 0, Ordering::AcqRel, Ordering::Relaxed);
        }
        return;
    }
    let mut free = None;
    for (i, cell) in HOT_LIVE.iter().enumerate() {
        let v = cell.load(Ordering::Relaxed);
        if v == this {
            HOT_SEEN[i].store(now, Ordering::Relaxed);
            return;
        }
        if free.is_none() && (v == 0 || now.saturating_sub(HOT_SEEN[i].load(Ordering::Relaxed)) > 3_000_000) {
            free = Some(i);
        }
    }
    if let Some(i) = free {
        HOT_SEEN[i].store(now, Ordering::Relaxed);
        HOT_LIVE[i].store(this, Ordering::Release);
    }
}

fn remember(nav: u64, now: u64) {
    let mut free = None;
    for (i, cell) in LIVE.iter().enumerate() {
        let v = cell.load(Ordering::Relaxed);
        if v == nav {
            LIVE_SEEN[i].store(now, Ordering::Relaxed);
            return;
        }
        if free.is_none() && (v == 0 || now.saturating_sub(LIVE_SEEN[i].load(Ordering::Relaxed)) > 10 * LIVE_FRESH_US) {
            free = Some(i);
        }
    }
    if let Some(i) = free {
        LIVE_SEEN[i].store(now, Ordering::Relaxed);
        LIVE[i].store(nav, Ordering::Release);
    }
}

fn forget(nav: u64) {
    for cell in &LIVE {
        let _ = cell.compare_exchange(nav, 0, Ordering::AcqRel, Ordering::Relaxed);
    }
}

/// From the thunks: `id` = index in [`NAV_SLOTS`], `this` = the nav. On
/// whatever thread the title runs that navigation's call: the look at its
/// screen runs there, one at a time (`STATE` taken with `try_lock`; busy =
/// skipped, the next call looks).
unsafe extern "C" fn on_nav(id: u32, this: u64) {
    // SAFETY: `this` is the navigation behaviour whose vtable slot the title just called (our
    // thunk passes its `rcx`); every other address is read out of it, on this call's thread.
    unsafe {
        let Some(&(slot, _)) = NAV_SLOTS.get(id as usize) else {
            return;
        };
        SLOT_CALLS[id as usize].fetch_add(1, Ordering::Relaxed);
        if slot as u32 == SLOT_DTOR {
            forget(this);
            return;
        }
        if slot == 8 {
            // SAFETY: a plain thread query.
            let thread = windows_sys::Win32::System::Threading::GetCurrentThreadId();
            NAV_EVENT_THREAD.store(thread, Ordering::Relaxed);
        }
        let now = now_us();
        remember(this, now);
        let base = BASE.load(Ordering::Acquire);
        if base == 0 || IN_TICK.with(Cell::get) {
            return;
        }
        if frame_live() {
            // The measurement: is the navigation's event handler on the UI's frame thread?
            if slot == 8 {
                // SAFETY: a plain thread query.
                let thread = windows_sys::Win32::System::Threading::GetCurrentThreadId();
                if thread == LAST_FRAME_THREAD.load(Ordering::Relaxed) {
                    NAV_SAME_THREAD.fetch_add(1, Ordering::Relaxed);
                } else {
                    NAV_OTHER_THREAD.fetch_add(1, Ordering::Relaxed);
                }
            }
            return;
        }
        // Cheap global gate first (any root), then the per-root one in `tick`.
        if now.saturating_sub(LAST_TICK_US.load(Ordering::Relaxed)) < TICK_EVERY_US / 4 {
            return;
        }
        let Some(root) = root_of(base, this) else {
            return;
        };
        let mut st = match STATE.try_lock() {
            Ok(st) => st,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                BUSY.fetch_add(1, Ordering::Relaxed);
                return;
            }
        };
        LAST_TICK_US.store(now, Ordering::Relaxed);
        // SAFETY: a plain thread query.
        let thread = windows_sys::Win32::System::Threading::GetCurrentThreadId();
        IN_TICK.with(|c| c.set(true));
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: inside the title's call on `root`'s tree; every call's
            // bytes matched at install.
            tick(base, &mut st, root, thread);
        }));
        drop(st);
        IN_TICK.with(|c| c.set(false));
        summary();
    }
}

// ---------------------------------------------------------------------------
// The mouse (the window's thread). No input is simulated: the window's thread
// only notes where the mouse is and what it asked for; the looks (inside the
// title's own calls of the screen's navigation) do it with the title's
// functions.
// ---------------------------------------------------------------------------

/// A left click on the let-go mouse is the menu's (not "capture the mouse").
pub(crate) fn wants_clicks() -> bool {
    menu_on()
}

fn client_norm(hwnd: HWND, x: i32, y: i32) -> Option<[f32; 2]> {
    // SAFETY: every address here is the title objects this look found (the caller's promise) or
    // read out of it through the checked `rd`, on the UI's owner thread (the title's own call or
    // its per-frame update), and the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let mut rect = RECT::default();
        // SAFETY: a plain query on a live window.
        if wm::GetClientRect(hwnd, &mut rect) == 0 {
            return None;
        }
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        (w > 0 && h > 0).then(|| [(x as f32 / w as f32).clamp(0.0, 1.0), (y as f32 / h as f32).clamp(0.0, 1.0)])
    }
}

/// The window's mouse messages (its thread). The title still gets them.
pub(crate) fn on_message(hwnd: HWND, message: u32, wparam: usize, lparam: isize) {
    if BASE.load(Ordering::Relaxed) == 0 || *MODE == Mode::Off {
        return;
    }
    let (x, y) = ((lparam & 0xffff) as i16 as i32, ((lparam >> 16) & 0xffff) as i16 as i32);
    match message {
        wm::WM_MOUSEMOVE => {
            // MK_LBUTTON: a button-up missed (focus lost) does not keep a drag going.
            BUTTON_HELD.store(wparam & 0x1 != 0, Ordering::Relaxed);
            if let Some([nx, ny]) = client_norm(hwnd, x, y) {
                POS_X.store(nx.to_bits(), Ordering::Relaxed);
                POS_Y.store(ny.to_bits(), Ordering::Relaxed);
                if menu_on() {
                    // Only a real move (a few pixels from the last one used)
                    // retargets the hover; it also resumes it after wheel/keys.
                    let packed = ANCHOR.load(Ordering::Relaxed);
                    let (ax, ay) = ((packed >> 32) as i32, packed as u32 as i32);
                    let real = packed == u64::MAX
                        || (x - ax).abs() >= MOVE_THRESHOLD_PX
                        || (y - ay).abs() >= MOVE_THRESHOLD_PX;
                    if real {
                        ANCHOR.store(((x as u32 as u64) << 32) | u64::from(y as u32), Ordering::Relaxed);
                        if HOVER_SUSPENDED.swap(false, Ordering::Relaxed) {
                            static LINES: AtomicU32 = AtomicU32::new(0);
                            if LINES.fetch_add(1, Ordering::Relaxed) < 20 {
                                tracing::info!("menu pointer: hover resumed by mouse move");
                            }
                        }
                        mouse_moved([nx, ny]);
                    }
                }
            }
        }
        wm::WM_LBUTTONDOWN => {
            // The key-remap page is capturing (a mouse button may be the new
            // key): the click belongs to it, not to the menu.
            if crate::keymapscreen::capturing() {
                return;
            }
            // On the world map only a click on its tab bar or side bar is ours.
            if menu_on()
                && let Some([nx, ny]) = client_norm(hwnd, x, y)
                && (!map_on() || map_ui_at([nx, ny]))
            {
                POS_X.store(nx.to_bits(), Ordering::Relaxed);
                POS_Y.store(ny.to_bits(), Ordering::Relaxed);
                HOVER_SUSPENDED.store(false, Ordering::Relaxed);
                // Done at the next frame look (owner thread): focus, accept,
                // tab or value, with the title's functions.
                CLICK_POS_X.store(nx.to_bits(), Ordering::Relaxed);
                CLICK_POS_Y.store(ny.to_bits(), Ordering::Relaxed);
                CLICK_PENDING.store(true, Ordering::Relaxed);
                BUTTON_HELD.store(true, Ordering::Relaxed);
            }
        }
        wm::WM_LBUTTONUP => BUTTON_HELD.store(false, Ordering::Relaxed),
        wm::WM_RBUTTONDOWN => {
            // The key-remap page is capturing: the button may be the new key.
            if crate::keymapscreen::capturing() {
                return;
            }
            // Looked at in the next frame look: a key-mapping row under it
            // gets that slot cleared; anywhere else nothing is done.
            if menu_on()
                && let Some([nx, ny]) = client_norm(hwnd, x, y)
                && (!map_on() || map_ui_at([nx, ny]))
            {
                RCLICK_POS_X.store(nx.to_bits(), Ordering::Relaxed);
                RCLICK_POS_Y.store(ny.to_bits(), Ordering::Relaxed);
                RCLICK_PENDING.store(true, Ordering::Relaxed);
            }
        }
        wm::WM_MOUSEWHEEL => {
            // On the world map the wheel zooms the map, except over its tab bar or side bar.
            let pos = [f32::from_bits(POS_X.load(Ordering::Relaxed)), f32::from_bits(POS_Y.load(Ordering::Relaxed))];
            if !menu_on() || crate::keymapscreen::capturing() || (map_on() && !map_ui_at(pos)) {
                WHEEL_REST.store(0, Ordering::Relaxed);
                return;
            }
            let delta = i32::from(((wparam >> 16) & 0xffff) as u16 as i16);
            let total = WHEEL_REST.fetch_add(delta, Ordering::Relaxed) + delta;
            let notches = total / WHEEL_NOTCH;
            if notches != 0 {
                WHEEL_REST.fetch_sub(notches * WHEEL_NOTCH, Ordering::Relaxed);
                // The wheel owns the focus now, not the item under the mouse.
                suspend_hover("wheel");
                WHEEL_STEPS.fetch_add(notches.clamp(-8, 8), Ordering::Relaxed);
                WHEELS.fetch_add(u64::from(notches.unsigned_abs()), Ordering::Relaxed);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Install.
// ---------------------------------------------------------------------------

/// A class's vtable slots through a noting thunk `callback(slot, this)`.
///
/// # Safety
/// As [`install`].
unsafe fn install_class(base: usize, name: &str, vtable: usize, first: [usize; 3], slots: &[(usize, usize)], callback: usize) {
    // SAFETY: `base` is the mapped title image and no title thread runs yet (the caller's
    // promise): only the class's `.rdata` slots and our own allocation are read and written.
    unsafe {
        let slot_now = |slot: usize| -> usize {
            // SAFETY: inside the mapped image (checked below).
            ((base + vtable + slot * 8) as *const usize).read_unaligned()
        };
        let holds = |slot: usize, function: usize| -> bool {
            slot_now(slot) == base + function
                || crate::vtslot::original_at(base + vtable + slot * 8) == Some(base + function)
        };
        if vtable + 0x100 > image_size(base) || (0..3).any(|i| !holds(i, first[i])) || slots.iter().any(|&(slot, f)| !holds(slot, f)) {
            tracing::warn!(name, "menu pointer: not build 1.0.2.1's vtable: class not noted");
            return;
        }
        let codes: Vec<Vec<u8>> = slots
            .iter()
            .map(|&(slot, _)| crate::vtslot::thunk_with(slot as u32, callback, slot_now(slot)))
            .collect();
        let stride = codes.iter().map(Vec::len).max().unwrap_or(0).next_multiple_of(16);
        let bytes = stride * codes.len();
        // SAFETY: a fresh allocation of ours.
        let page = VirtualAlloc(std::ptr::null(), bytes, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
        if page == 0 {
            return;
        }
        for (i, code) in codes.iter().enumerate() {
            // SAFETY: inside our allocation.
            std::ptr::copy_nonoverlapping(code.as_ptr(), (page + i * stride) as *mut u8, code.len());
        }
        let mut old = 0;
        // SAFETY: our allocation.
        if VirtualProtect(page as _, bytes, PAGE_EXECUTE_READ, &mut old) == 0 {
            return;
        }
        let mut written = 0;
        for (i, &(slot, _)) in slots.iter().enumerate() {
            let at = base + vtable + slot * 8;
            let expected = slot_now(slot);
            let mut was = 0;
            // SAFETY: an 8-byte pointer in `.rdata`, read above; no title thread runs.
            {
                if VirtualProtect(at as _, 8, PAGE_READWRITE, &mut was) == 0 {
                    continue;
                }
                if (at as *const usize).read_unaligned() == expected {
                    (at as *mut usize).write_unaligned(page + i * stride);
                    written += 1;
                    crate::vtslot::note(at, expected);
                }
                VirtualProtect(at as _, 8, was, &mut was);
            }
        }
        tracing::info!(name, slots = written, "menu pointer: class noted (its objects are logged with their rects in the dumps)");
    }
}

/// The same cursor update after the UI manager's own queue drain
/// (`0xcab0f0`, `call 0x31f670` at `0xcab13e`), for the screens where the
/// skeleton's `0x31f560` does not run.
///
/// # Safety
/// As [`install`].
unsafe fn install_manager_frame(base: usize) {
    // SAFETY: `base` is the mapped title image and no title thread runs yet (the caller's
    // promise): the manager update's call site is redirected by `callhook`.
    unsafe {
        if !bytes_match(base, MANAGER_UPDATE, &MANAGER_UPDATE_CODE) || !bytes_match(base, QUEUE_DRAIN, &QUEUE_DRAIN_CODE) {
            tracing::warn!("menu pointer: not build 1.0.2.1's UI manager update: before a game is loaded the looks stay on the navigation's events");
            return;
        }
        let stub = match callhook::after_stub(manager_drain_after) {
            Ok(stub) => stub,
            Err(e) => {
                tracing::warn!(error = %e, "menu pointer: no stub for the UI manager update: before a game is loaded the looks stay on the navigation's events");
                return;
            }
        };
        MANAGER_DRAIN_AFTER.store(stub, Ordering::Relaxed);
        // SAFETY: the caller's promise; `redirect_call` checks the call's target.
        match callhook::redirect_call(base + MANAGER_DRAIN_SITE, base + QUEUE_DRAIN, manager_drain_before) {
            Ok(()) => tracing::info!(
                site = format_args!("{:#x}", PREFERRED + MANAGER_DRAIN_SITE),
                "menu pointer: where 0x31f560 does not run, the cursor update runs in the UI manager's update (0xcab0f0, after its queue drain)"
            ),
            Err(e) => {
                MANAGER_DRAIN_AFTER.store(0, Ordering::Relaxed);
                tracing::warn!(error = %e, "menu pointer: the UI manager update's call differs: before a game is loaded the looks stay on the navigation's events");
            }
        }
    }
}

/// Our cursor update after the UI's queue drain in `0x31f560`.
///
/// # Safety
/// As [`install`].
unsafe fn install_frame(base: usize) {
    // SAFETY: `base` is the mapped title image and no title thread runs yet (the caller's
    // promise): the frame update's call site is redirected by `callhook`.
    unsafe {
        if !bytes_match(base, FRAME_UPDATE, &FRAME_UPDATE_CODE) || !bytes_match(base, QUEUE_DRAIN, &QUEUE_DRAIN_CODE) {
            tracing::warn!("menu pointer: not build 1.0.2.1's UI frame update: the looks stay on the navigation's events");
            return;
        }
        let stub = match callhook::after_stub(drain_after) {
            Ok(stub) => stub,
            Err(e) => {
                tracing::warn!(error = %e, "menu pointer: no stub for the UI frame update: the looks stay on the navigation's events");
                return;
            }
        };
        FRAME_DRAIN_AFTER.store(stub, Ordering::Relaxed);
        // SAFETY: the caller's promise; `redirect_call` checks the call's target.
        match callhook::redirect_call(base + QUEUE_DRAIN_SITE, base + QUEUE_DRAIN, drain_before) {
            Ok(()) => tracing::info!(
                site = format_args!("{:#x}", PREFERRED + QUEUE_DRAIN_SITE),
                "menu pointer: the cursor update runs in the UI's per-frame update (0x31f560, after its queue drain 0x31f670)"
            ),
            Err(e) => {
                FRAME_DRAIN_AFTER.store(0, Ordering::Relaxed);
                tracing::warn!(error = %e, "menu pointer: the UI frame update's call differs: the looks stay on the navigation's events");
            }
        }
    }
}

/// The hotkey behaviours' slots 0 and 8 through a noting thunk (log only).
///
/// # Safety
/// As [`install`].
unsafe fn install_hotkeys(base: usize) {
    // SAFETY: `base` is the mapped title image and no title thread runs yet (the caller's
    // promise): only the hotkey class's `.rdata` slots and our own allocation are read and
    // written.
    unsafe {
        let slot_now = |slot: usize| -> usize {
            // SAFETY: inside the mapped image (the caller checked its size).
            ((base + HOTKEY_VTABLE + slot * 8) as *const usize).read_unaligned()
        };
        let holds = |slot: usize, function: usize| -> bool {
            slot_now(slot) == base + function
                || crate::vtslot::original_at(base + HOTKEY_VTABLE + slot * 8) == Some(base + function)
        };
        if HOTKEY_VTABLE + 0x50 > image_size(base)
            || (0..3).any(|i| !holds(i, HOTKEY_FIRST[i]))
            || HOTKEY_SLOTS.iter().any(|&(slot, f)| !holds(slot, f))
        {
            tracing::warn!("menu pointer: not build 1.0.2.1's hotkey vtable: tabs not logged");
            return;
        }
        let codes: Vec<Vec<u8>> = HOTKEY_SLOTS
            .iter()
            .map(|&(slot, _)| crate::vtslot::thunk_with(slot as u32, on_hotkey as *const () as usize, slot_now(slot)))
            .collect();
        let stride = codes.iter().map(Vec::len).max().unwrap_or(0).next_multiple_of(16);
        let bytes = stride * codes.len();
        // SAFETY: a fresh allocation of ours.
        let page = VirtualAlloc(std::ptr::null(), bytes, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
        if page == 0 {
            return;
        }
        for (i, code) in codes.iter().enumerate() {
            // SAFETY: inside our allocation.
            std::ptr::copy_nonoverlapping(code.as_ptr(), (page + i * stride) as *mut u8, code.len());
        }
        let mut old = 0;
        // SAFETY: our allocation.
        if VirtualProtect(page as _, bytes, PAGE_EXECUTE_READ, &mut old) == 0 {
            return;
        }
        let mut written = 0;
        for (i, &(slot, _)) in HOTKEY_SLOTS.iter().enumerate() {
            let at = base + HOTKEY_VTABLE + slot * 8;
            let expected = slot_now(slot);
            let mut was = 0;
            // SAFETY: an 8-byte pointer in `.rdata`, read above; no title thread runs.
            {
                if VirtualProtect(at as _, 8, PAGE_READWRITE, &mut was) == 0 {
                    continue;
                }
                if (at as *const usize).read_unaligned() == expected {
                    (at as *mut usize).write_unaligned(page + i * stride);
                    written += 1;
                    crate::vtslot::note(at, expected);
                }
                VirtualProtect(at as _, 8, was, &mut was);
            }
        }
        tracing::info!(slots = written, "menu pointer: hotkey behaviours noted (tabs are logged with their rects in the dumps)");
    }
}

/// Points the navigation class's slots at thunks of ours when
/// `LARP_MENU_POINTER` is on and every function used is build 1.0.2.1's.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet. Call it
/// after the other hooks on the same vtables (`crate::vtslot`).
pub unsafe fn install(base: usize) {
    // SAFETY: `base` is the mapped title image and no title thread runs yet (the caller's
    // promise): its headers, code bytes and `.rdata` slots are read, and only those slots and our
    // own allocations are written.
    unsafe {
        if *MODE == Mode::Off {
            return;
        }
        let size = image_size(base);
        // Every code byte check (a function's entry, a type id, a vtable slot):
        // the first that differs is named in the warning.
        let plain: &[(usize, &[u8])] = &[
            (FOCUS_NEAREST, &FOCUS_NEAREST_CODE),
            (NAV_STEP, &NAV_STEP_CODE),
            (NAV_STEP_BYTES_AT, &NAV_STEP_BYTES_CODE),
            (NAV_STEP_TYPE_CMP, &NAV_STEP_TYPE_CMP_CODE),
            (STEP_MESSAGE_TYPE_ID, &STEP_MESSAGE_TYPE.to_le_bytes()),
            (DROP_BRANCH, &DROP_BRANCH_CODE),
            (SET_HOVERED, &SET_HOVERED_CODE),
            (SEL_TYPE_READ, &SEL_TYPE_READ_CODE),
            (TAB_TYPE_READ, &TAB_TYPE_READ_CODE),
            (RANGED_TYPE_READ, &RANGED_TYPE_READ_CODE),
            (ACTIVATE, &ACTIVATE_CODE),
            (CONTROL_TYPE_READ, &CONTROL_TYPE_READ_CODE),
            (TAB_APPLY, &TAB_APPLY_CODE),
            (ADJ_TYPE_READ, &ADJ_TYPE_READ_CODE),
            (ADJ_MESSAGE_TYPE, &ADJ_MESSAGE_TYPE_CODE),
            (TAB_PREV, &TAB_PREV_CODE),
            (TAB_NEXT, &TAB_NEXT_CODE),
            (RANGED_STEP, &RANGED_STEP_CODE),
            (RANGED_SET, &RANGED_SET_CODE),
            (ITEM_UNFOCUSED, &ITEM_UNFOCUSED_CODE),
            (ITEM_FOCUSED, &ITEM_FOCUSED_CODE),
            (FOCUS_TYPE_READ, &FOCUS_TYPE_READ_CODE),
            (BEHAVIOUR_FIND, &BEHAVIOUR_FIND_CODE),
            (ITEM_KEEPS_FOCUS, &ITEM_KEEPS_FOCUS_CODE),
            (WIDGET_RECT, &WIDGET_RECT_CODE),
            (WIDGET_CHILDREN, &WIDGET_CHILDREN_CODE),
            (WIDGET_FOCUSABLE, &WIDGET_FOCUSABLE_CODE),
            (NAV_WIDGET_FOCUSABLE, &NAV_WIDGET_FOCUSABLE_CODE),
            (FUNCTOR_MANAGER, &FUNCTOR_MANAGER_CODE),
            (EMPTY_FUNCTION, &[0xc3]),
            (AS_WIDGET, &AS_WIDGET_CODE),
            (WIDGET_TYPE_READ, &WIDGET_TYPE_READ_CODE),
            (TAB_HEADER_TYPE_READ, &TAB_HEADER_TYPE_READ_CODE),
            (TAB_ITEM_TYPE_READ, &TAB_ITEM_TYPE_READ_CODE),
            (TAB_SELECT, &TAB_SELECT_CODE),
            (TAB_NEXT_VISIBLE, &TAB_NEXT_VISIBLE_CODE),
            (TAB_PREV_VISIBLE, &TAB_PREV_VISIBLE_CODE),
            (ACCEPT_TYPE_READ, &ACCEPT_TYPE_READ_CODE),
            // The type ids are joaat of the class names (initialized data).
            (TAB_HEADER_TYPE_ID, &0xc717_cd6e_u32.to_le_bytes()),
            (TAB_ITEM_TYPE_ID, &0x0966_3b0d_u32.to_le_bytes()),
            (ACCEPT_TYPE_ID, &0x4557_a5df_u32.to_le_bytes()),
            (RESET_SINGLE_TYPE_ID, &0x8e7c_f5a6_u32.to_le_bytes()),
            (MENU_OPTION_TYPE_ID, &MENU_OPTION_TYPE_VALUE.to_le_bytes()),
            (FOCUSED_WIDGET, &FOCUSED_WIDGET_CODE),
        ];
        let first_bad = plain
            .iter()
            .find(|&&(rva, code)| !bytes_match(base, rva, code))
            .map(|&(rva, _)| rva)
            .or_else(|| {
                STEP_MESSAGE_SLOTS.iter().enumerate().find_map(|(i, &f)| {
                    let at = STEP_MESSAGE_VTABLE + i * 8;
                    (!bytes_match(base, at, &((base + f) as u64).to_le_bytes())).then_some(at)
                })
            })
            .or_else(|| HANDLERS.iter().zip(HANDLER_CODES.iter()).find(|&(&f, c)| !bytes_match(base, f, c)).map(|(&f, _)| f));
        let code_ok = first_bad.is_none();
        let Some(sections) = sections_of(base) else {
            tracing::warn!("menu pointer: the title's .text/.rdata not found: no mouse on the menus' items");
            return;
        };
        // The widget class's own IsA must have the shape our class test relies on.
        if let Some(rva) = first_bad {
            tracing::warn!(
                at = format_args!("{:#x}", PREFERRED + rva),
                "menu pointer: these bytes are not build 1.0.2.1's (another build, or a detour another module placed first: the pointer installs before them): no mouse on the menus' items"
            );
            return;
        }
        if !code_ok || NAV_VTABLE + 0x100 > size || !isa_shaped(&sections, (base + WIDGET_ISA) as u64) {
            tracing::warn!("menu pointer: not build 1.0.2.1's code (the widget class test): no mouse on the menus' items");
            return;
        }
        // The tab bar's own input object (LB/RB's path): its handler, its
        // vtable's slot 21 and the ItemNavigate type id, all 1.0.2.1's.
        let tab_page_ok = bytes_match(base, TAB_INPUT_HANDLER, &TAB_INPUT_HANDLER_CODE)
            && bytes_match(base, TAB_INPUT_VTABLE + 21 * 8, &((base + TAB_INPUT_HANDLER) as u64).to_le_bytes())
            && bytes_match(base, NAV_MESSAGE_TYPE_ID, &NAV_MESSAGE_TYPE_VALUE.to_le_bytes());
        TAB_PAGE_OK.store(tab_page_ok, Ordering::Relaxed);
        // The panels' scroll (the right stick's message): the handler, its
        // vtable's slot 21, the speed, the type getter and the type id, 1.0.2.1's.
        let secondary_ok = bytes_match(base, SECONDARY_SCROLL_HANDLER, &SECONDARY_SCROLL_HANDLER_CODE)
            && bytes_match(base, SECONDARY_SCROLL_VTABLE + 21 * 8, &((base + SECONDARY_SCROLL_HANDLER) as u64).to_le_bytes())
            && bytes_match(base, SECONDARY_SCROLL_SPEED, &SECONDARY_SCROLL_SPEED_CODE)
            && bytes_match(base, ANALOG_SECONDARY_TYPE_READ, &ANALOG_SECONDARY_TYPE_READ_CODE)
            && bytes_match(base, ANALOG_SECONDARY_TYPE_ID, &ANALOG_SECONDARY_TYPE_VALUE.to_le_bytes());
        SECONDARY_SCROLL_OK.store(secondary_ok, Ordering::Relaxed);
        tracing::info!(
            ok = secondary_ok,
            stick_per_notch = WHEEL_PANEL_STICK,
            "menu pointer: wheel over a panel = the right stick's AnalogMoveSecondary to its uiScreenSecondaryScrollBehavior (0x232d0d0); over a list = the D-pad step"
        );
        // The input context's vtable (its event handler in slot 4).
        let ctx_ok = bytes_match(base, CTX_VTABLE + CTX_HANDLER_SLOT * 8, &((base + CTX_HANDLER) as u64).to_le_bytes());
        CTX_OK.store(ctx_ok, Ordering::Relaxed);
        let focus_sync_ok = bytes_match(base, FOCUS_SYNC, &FOCUS_SYNC_CODE);
        FOCUS_SYNC_OK.store(focus_sync_ok, Ordering::Relaxed);
        tracing::info!(
            ok = focus_sync_ok,
            "menu pointer: after a native focus (0x232ed00) the nav's focus state is synced (0x57ceda0, as the D-pad's step: FocusLinearIndex and its bindings)"
        );
        tracing::info!(
            ok = ctx_ok,
            "menu pointer: input contexts known (screen + 0x1f8, vtable 0x14619e180): two focused screens of different contexts get one input"
        );
        tracing::info!(
            ok = tab_page_ok,
            handler = format_args!("{:#x}", PREFERRED + TAB_INPUT_HANDLER),
            vtable = format_args!("{:#x}", PREFERRED + TAB_INPUT_VTABLE),
            "menu pointer: tab clicks go as LB/RB (ItemNavigatePage to the bar's input object, header + 0x1d8) when ok; else 0x2a2eb70"
        );
        // Each slot holds build 1.0.2.1's function, or the UI probe's thunk of it.
        let slot_now = |slot: usize| -> usize {
            // SAFETY: inside the mapped image (checked above).
            ((base + NAV_VTABLE + slot * 8) as *const usize).read_unaligned()
        };
        let holds = |slot: usize, function: usize| -> bool {
            let now = slot_now(slot);
            now == base + function || crate::vtslot::original_at(base + NAV_VTABLE + slot * 8) == Some(base + function)
        };
        if (0..3).any(|i| !holds(i, NAV_FIRST[i])) || NAV_SLOTS.iter().any(|&(slot, f)| !holds(slot, f)) {
            tracing::warn!(
                vtable = format_args!("{:#x}", PREFERRED + NAV_VTABLE),
                "menu pointer: not build 1.0.2.1's navigation vtable: no mouse on the menus' items"
            );
            return;
        }
        let codes: Vec<Vec<u8>> = NAV_SLOTS
            .iter()
            .enumerate()
            .map(|(i, &(slot, _))| crate::vtslot::thunk_with(i as u32, on_nav as *const () as usize, slot_now(slot)))
            .collect();
        let stride = codes.iter().map(Vec::len).max().unwrap_or(0).next_multiple_of(16);
        let bytes = stride * codes.len();
        // SAFETY: a fresh allocation of ours.
        let page = VirtualAlloc(std::ptr::null(), bytes, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
        if page == 0 {
            tracing::warn!("menu pointer: no memory for the thunks: no mouse on the menus' items");
            return;
        }
        for (i, code) in codes.iter().enumerate() {
            // SAFETY: inside our allocation.
            std::ptr::copy_nonoverlapping(code.as_ptr(), (page + i * stride) as *mut u8, code.len());
        }
        let mut old = 0;
        // SAFETY: our allocation.
        if VirtualProtect(page as _, bytes, PAGE_EXECUTE_READ, &mut old) == 0 {
            tracing::warn!("menu pointer: the thunks could not be made executable: no mouse on the menus' items");
            return;
        }
        let _ = SECTIONS.set(sections);
        BASE.store(base, Ordering::Release);
        let mut written = 0;
        for (i, &(slot, _)) in NAV_SLOTS.iter().enumerate() {
            let at = base + NAV_VTABLE + slot * 8;
            let expected = slot_now(slot);
            let mut was = 0;
            // SAFETY: an 8-byte pointer in the image's `.rdata`, read above; no
            // title thread runs, so nothing reads it meanwhile.
            {
                if VirtualProtect(at as _, 8, PAGE_READWRITE, &mut was) == 0 {
                    continue;
                }
                if (at as *const usize).read_unaligned() == expected {
                    (at as *mut usize).write_unaligned(page + i * stride);
                    written += 1;
                    crate::vtslot::note(at, expected);
                }
                VirtualProtect(at as _, 8, was, &mut was);
            }
        }
        if written != NAV_SLOTS.len() {
            tracing::warn!(written, "menu pointer: not every navigation slot could be taken");
        }
        // SAFETY: the caller's promise.
        install_hotkeys(base);
        // SAFETY: the caller's promise.
        install_class(base, "tab selectable", TAB_VTABLE, TAB_FIRST, &TAB_SLOTS, on_tab as *const () as usize);
        // SAFETY: the caller's promise.
        install_class(
                base,
                "uiMapCursorBehavior (the world map's screen)",
                MAP_CURSOR_VTABLE,
                MAP_CURSOR_FIRST,
                &MAP_CURSOR_SLOTS,
                on_map_cursor as *const () as usize,
            );
        // SAFETY: the caller's promise.
        install_frame(base);
        install_manager_frame(base);
        tracing::info!(
            mode = ?*MODE,
            slots = written,
            vtable = format_args!("{:#x}", PREFERRED + NAV_VTABLE),
            focus_call = format_args!("{:#x}", PREFERRED + FOCUS_NEAREST),
            step_call = format_args!("{:#x}", PREFERRED + NAV_STEP),
            "menu pointer: the menus' navigation goes through us (no simulated input: hover/click focus natively, the wheel takes the title's D-pad step; accept and back pending)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_just_below_the_settings_tab_bar_hits_its_tab() {
        // Build #12: the bar [160, 152, 1816, 72], the click (682.7, 229.9).
        let bar = [160.0, 152.0, 1816.0, 72.0];
        let p = [682.701_35, 229.889_14];
        assert!(!contains(&bar, p));
        assert!(contains(&tab_band(&bar), p));
        let q = into_bar(&bar, p);
        assert!(contains(&bar, q));
        // Tab 1 ("CONTROL SCHEME") spans 408.45..899.1.
        assert!(q[0] >= 408.45 && q[0] < 899.1);
        // The Settings list (top 348) stays out of the band.
        assert!(!contains(&tab_band(&bar), [682.0, 348.0]));
    }

    #[test]
    fn wheel_direction_follows_the_lists_axis() {
        // Settings list: no column, a row (leaf_grid=-1,2): up = previous row.
        assert_eq!(wheel_direction(-1, 2, true), (0, -1));
        assert_eq!(wheel_direction(-1, 2, false), (0, 1));
        // Only a column: a horizontal list.
        assert_eq!(wheel_direction(3, -1, true), (-1, 0));
        assert_eq!(wheel_direction(3, -1, false), (1, 0));
        // A grid or nothing known yet: rows.
        assert_eq!(wheel_direction(1, 1, false), (0, 1));
        assert_eq!(wheel_direction(-1, -1, true), (0, -1));
    }

    #[test]
    fn step_message_has_the_handlers_layout() {
        assert_eq!(std::mem::offset_of!(StepMessage, zero), 8);
        assert_eq!(std::mem::offset_of!(StepMessage, flag), 0xc);
        assert_eq!(std::mem::offset_of!(StepMessage, dx), 0x10);
        assert_eq!(std::mem::offset_of!(StepMessage, dy), 0x11);
        assert_eq!(std::mem::size_of::<StepMessage>(), 0x40);
    }
}
