//! The menu pointer: the item under the mouse gets the title's focus and hover.

use super::*;

pub(super) static FOCUS_SYNCS: AtomicU64 = AtomicU64::new(0);
/// The title's "lost the focus" / "got the focus" messages to an item
/// (`0x230b6e0` sends them when the nav's focus moves): they light or dim
/// the item, the nav's index is not touched.
pub(super) const ITEM_UNFOCUSED: usize = 0x0230_b540;
pub(super) const ITEM_UNFOCUSED_CODE: [u8; 12] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x40, 0x48, 0x8d, 0x7c, 0x24, 0x28];
pub(super) const ITEM_FOCUSED: usize = 0x0230_b790;
pub(super) const ITEM_FOCUSED_CODE: [u8; 11] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x38, 0x48, 0x8d, 0x7c, 0x24, 0x28];
pub(super) const FOCUS_TYPE_ID: usize = 0x0685_aaa0;
pub(super) const ITEM_KEEPS_FOCUS: usize = 0x0230_b170;
pub(super) const ITEM_KEEPS_FOCUS_CODE: [u8; 11] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d, 0x7c, 0x24, 0x24];
/// `Widget::SetHovered(widget, on)` (`0x2a2fb80`): `+0x1c0`, then HoverOn
/// (`0x146317380`) / HoverOff (`0x1463173c0`) to the widget's behaviours;
/// the focusable's handler (`0x1a3eee0`) calls `Focusable::SetHovered`
/// (`0x230afe0`, `+0x41`, publishes `Hovered`). The start of that chain (the
/// cursor manager, the PC build of the same UI `4df57c`) was removed from the title: we are it.
pub(super) const SET_HOVERED: usize = 0x02a2_fb80;
pub(super) const SET_HOVERED_CODE: [u8; 12] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x38, 0x38, 0x91, 0xc0, 0x01, 0x00, 0x00];
pub(super) const DROP_BRANCH: usize = 0x0232_e8a0;
pub(super) const DROP_BRANCH_CODE: [u8; 13] = [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xc8, 0x66, 0x83, 0x78, 0x68, 0x00];
pub(super) const NAV_READY: u64 = 0x1a8;
pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title's "focus the item nearest to a point" in a nav (`0x232ed00`).
///
/// # Safety
/// Inside a call of the title on that screen, a live nav, the call's bytes matched at install.
pub(super) unsafe fn focus_nearest(base: usize, nav: u64, point: [f32; 2]) -> u8 {
    // SAFETY: every address here is `nav` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        if !is_nav(base, nav) {
            return 0;
        }
        let p = Rect16([point[0], point[1], 0.0, 0.0]);
        type NearestFn = unsafe extern "C" fn(u64, *const [f32; 4]) -> u8;
        // SAFETY: the caller's promise; the point is read as 8 bytes.
        let took = std::mem::transmute::<usize, NearestFn>(base + FOCUS_NEAREST)(nav, &p.0) & 1;
        if took == 1 && FOCUS_SYNC_OK.load(Ordering::Relaxed) {
            // What the D-pad's step does after its move: the nav's focus state
            // (FocusLinearIndex and its bindings) from the item now focused.
            type SyncFn = unsafe extern "C" fn(u64);
            // SAFETY: the caller's promise; a validated nav, the function's bytes matched at install.
            std::mem::transmute::<usize, SyncFn>(base + FOCUS_SYNC)(nav);
            FOCUS_SYNCS.fetch_add(1, Ordering::Relaxed);
        }
        took
    }
}

/// The title's "this branch loses the focus" (`0x232e8a0`): down to its
/// focused leaf, clears the leaf's focus state and its "has focus" byte.
/// The D-pad's move between panels (`0x2330070`) calls it on the child it
/// leaves.
///
/// # Safety
/// Inside a call of the title on that screen, a live nav, the call's bytes matched at install.
pub(super) unsafe fn drop_branch_focus(base: usize, nav: u64) {
    // SAFETY: every address here is `nav` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        if !is_nav(base, nav) {
            return;
        }
        type DropFn = unsafe extern "C" fn(u64);
        // SAFETY: the caller's promise.
        std::mem::transmute::<usize, DropFn>(base + DROP_BRANCH)(nav);
    }
}

/// Puts the title's focus on `target` with the title's functions: when it
/// is in another nav than the focused item, the branch that has the focus
/// under their common parent loses it first (`0x232e8a0`, as the D-pad's
/// move between panels does), then the target's nav focuses it
/// (`0x232ed00`, which also tells the parents, `0x232e720`).
///
/// # Safety
/// Inside a call of the title on that screen, the calls' bytes matched at install.
pub(super) unsafe fn focus_native(base: usize, st: &mut State, r: &Root, target: &Item, cause: &str) -> bool {
    // SAFETY: every address here is `r`, `target` (the caller's promise) or read out of it through
    // the checked `rd`, on the UI's owner thread (the title's own call or its per-frame update),
    // and the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let from = r.items.iter().find(|i| i.widget == r.focused).copied();
        let mut dropped = 0u64;
        if let Some(from) = from
            && from.leaf != target.leaf
        {
            // The target's ancestors (itself included).
            let mut ancestors = Vec::new();
            let mut at = target.leaf;
            for _ in 0..16 {
                if !is_nav(base, at) {
                    break;
                }
                ancestors.push(at);
                // SAFETY: a validated nav.
                at = rd::<u64>(at + NAV_PARENT);
                if at == 0 {
                    break;
                }
            }
            // Climb from the old leaf to the child of the common parent.
            let mut child = from.leaf;
            for _ in 0..16 {
                if !is_nav(base, child) {
                    break;
                }
                // SAFETY: a validated nav.
                let parent = rd::<u64>(child + NAV_PARENT);
                if parent == 0 || ancestors.contains(&parent) {
                    break;
                }
                child = parent;
            }
            if is_nav(base, child) && !ancestors.contains(&child) {
                // SAFETY: the caller's promise; a validated nav of this screen.
                drop_branch_focus(base, child);
                dropped = child;
                BRANCH_DROPS.fetch_add(1, Ordering::Relaxed);
            }
        }
        let point = centre(&target.rect);
        // SAFETY: the caller's promise; `target.leaf` was validated this look.
        let took = focus_nearest(base, target.leaf, point);
        // SAFETY: as above.
        let now_focused = focused_widget(base, r.nav);
        LAST_STEP_US.store(now_us(), Ordering::Relaxed);
        let ok = now_focused == target.widget;
        if ok {
            NATIVE_FOCUS.fetch_add(1, Ordering::Relaxed);
        } else {
            NATIVE_REFUSED.fetch_add(1, Ordering::Relaxed);
        }
        if st.line() {
            // SAFETY: a validated leaf nav.
            let ready = rd::<u32>(target.leaf + NAV_READY);
            tracing::info!(
                cause,
                ok,
                took,
                item = format_args!("{:#x}", target.widget),
                index = target.index,
                leaf = format_args!("{:#x}", target.leaf),
                from_leaf = format_args!("{:#x}", from.map_or(0, |f| f.leaf)),
                branch_dropped = format_args!("{dropped:#x}"),
                leaf_ready = ready,
                focused_now = format_args!("{now_focused:#x}"),
                "menu pointer: focus put on the item natively (0x232e8a0 on the old branch when the panel changes, then 0x232ed00)"
            );
        }
        ok
    }
}

/// The hover waits for a real mouse move (after the wheel or keys moved the focus).
pub(super) static HOVER_SUSPENDED: AtomicBool = AtomicBool::new(false);
pub(super) static ANCHOR: AtomicU64 = AtomicU64::new(u64::MAX);
pub(super) static LAST_STEP_US: AtomicU64 = AtomicU64::new(0);
/// A move this far (client pixels, either axis) is a real move.
pub(super) const MOVE_THRESHOLD_PX: i32 = 3;
pub(super) fn suspend_hover(why: &str) {
    GOAL.store(0, Ordering::Relaxed);
    OFF_ITEMS.store(false, Ordering::Relaxed);
    if !HOVER_SUSPENDED.swap(true, Ordering::Relaxed) {
        static LINES: AtomicU32 = AtomicU32::new(0);
        if LINES.fetch_add(1, Ordering::Relaxed) < 20 {
            tracing::info!(why, "menu pointer: hover suspended by wheel/keys (until the mouse really moves)");
        }
    }
}

/// The mouse in the UI's coordinates (a share of the root's canvas).
pub(super) fn ui_point(canvas: &[f32; 4], pos: [f32; 2]) -> Option<[f32; 2]> {
    rect_ok(canvas).then(|| [canvas[0] + pos[0] * canvas[2], canvas[1] + pos[1] * canvas[3]])
}

/// # Safety
/// Inside a call of the title on that screen, a live widget, the call's bytes matched at install.
pub(super) unsafe fn highlight(base: usize, item: u64, on: bool) {
    // SAFETY: every address here is `item` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        type OffFn = unsafe extern "C" fn(u64, u32);
        type OnFn = unsafe extern "C" fn(u64);
        // Only on a widget that keeps the focus byte or has a focus behaviour
        // (the class test `has_hover_bytes` uses, or `0x0c80c30` by type).
        // `0x230b540`/`0x230b790` walk the widget's behaviour list themselves.
        if !widget_ok(item) {
            CLASS_SKIPS.fetch_add(1, Ordering::Relaxed);
            return;
        }
        // SAFETY: the caller's promise.
        let (keeps, _, behaviour) = focus_state(base, item);
        if !keeps && behaviour == 0 {
            CLASS_SKIPS.fetch_add(1, Ordering::Relaxed);
            return;
        }
        // SAFETY: the caller's promise; the class test passed.
        if on {
                std::mem::transmute::<usize, OnFn>(base + ITEM_FOCUSED)(item);
            } else {
                std::mem::transmute::<usize, OffFn>(base + ITEM_UNFOCUSED)(item, 0);
            }
    }
}

/// The item's focus state as the title keeps it: (kept by the widget
/// itself, the state byte or -1, the focus behaviour).
///
/// # Safety
/// Inside a call of the title on that screen, a live item, the calls' bytes matched at install.
pub(super) unsafe fn focus_state(base: usize, item: u64) -> (bool, i32, u64) {
    // SAFETY: every address here is `item` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        if !is_widget(item) {
            return (false, -1, 0);
        }
        // SAFETY: the caller's promise; a widget (class test).
        {
            let behaviour = behaviour_of(base, item, FOCUS_TYPE_ID);
            let keeps = has_hover_bytes(base, item);
            let state = if keeps {
                i32::from(rd::<u8>(item + 0x1c1))
            } else if ptr_ok(behaviour) {
                i32::from(rd::<u8>(behaviour + 0x40))
            } else {
                -1
            };
            (keeps, state, behaviour)
        }
    }
}

/// The widget is of the class that has the hover / focus bytes (`+0x1c0`,
/// `+0x1c1`): the title's own test before it writes `+0x1c1` (`0x230b170`, its
/// `vt+0x18` IsA). Other children of a list widget can be smaller objects
/// (0x1c0 bytes: `+0x1c0` is the next heap block's header; writing it broke
/// the title's free when the menu closed, test runs). Nothing
/// of ours reads or writes those bytes without this test.
///
/// # Safety
/// The UI's owner thread, the call's bytes matched at install.
pub(super) unsafe fn has_hover_bytes(base: usize, w: u64) -> bool {
    // SAFETY: every address here is `w` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        type KeepsFn = unsafe extern "C" fn(u64) -> u8;
        // SAFETY: the caller's promise; a widget by the class test first (its
        // slot 3, which `0x230b170` calls, is then an IsA).
        is_widget(w) && std::mem::transmute::<usize, KeepsFn>(base + ITEM_KEEPS_FOCUS)(w) & 1 != 0
    }
}

/// The widget's hover byte (`+0x1c0`), `None` when it is not of that class.
///
/// # Safety
/// As [`has_hover_bytes`].
pub(super) unsafe fn hover_byte(base: usize, w: u64) -> Option<u8> {
    // SAFETY: every address here is `w` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        // SAFETY: the caller's promise; read only after the class test.
        has_hover_bytes(base, w).then(|| rd::<u8>(w + 0x1c0))
    }
}

pub(super) static CLASS_SKIPS: AtomicU64 = AtomicU64::new(0);

/// `Widget::SetHovered`, only on a widget of that class. False: skipped.
///
/// # Safety
/// The UI's owner thread, a live widget, the call's bytes matched at install.
pub(super) unsafe fn set_hovered(base: usize, item: u64, on: bool) -> bool {
    // SAFETY: every address here is `item` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        // SAFETY: the caller's promise.
        // SetHovered also tells the widget's behaviours (their list walked by the title).
        if !widget_ok(item) || !has_hover_bytes(base, item) {
            CLASS_SKIPS.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        type SetFn = unsafe extern "C" fn(u64, u8);
        // SAFETY: the caller's promise; the class test passed.
        std::mem::transmute::<usize, SetFn>(base + SET_HOVERED)(item, u8::from(on));
        true
    }
}

/// The item's hover bytes: widget `+0x1c0`, focus behaviour `+0x41` (-1: none).
///
/// # Safety
/// As [`focus_state`].
pub(super) unsafe fn hover_bytes(base: usize, item: u64) -> (i32, i32) {
    // SAFETY: every address here is `item` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        // SAFETY: the caller's promise.
        let (_, _, behaviour) = focus_state(base, item);
        // SAFETY: a validated item and behaviour.
        (
                hover_byte(base, item).map_or(-1, i32::from),
                if behaviour != 0 { i32::from(rd::<u8>(behaviour + 0x41)) } else { -1 },
            )
    }
}

/// The item's behaviour of a type (by the class's type id read from
/// `type_rva`), or 0: what `0x0c80c30` → `0x230a660` does (the first entry of
/// the widget's list `{data, u16 count}` at `+0x78` whose `vt[3](b, &type)`
/// says yes), walked here with checked reads: the widget by the class test,
/// the list and each entry on the heap ([`behaviour_list`]), and only an
/// entry whose slot 3 has the IsA shape is asked. Earlier, the title's
/// walk ran on any pointer (crash `larp-image+0x230a693`).
///
/// # Safety
/// The UI's owner thread, the bytes of the IsA shapes and type getters matched at install.
pub(super) unsafe fn behaviour_of(base: usize, widget: u64, type_rva: usize) -> u64 {
    // SAFETY: every address here is `widget` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        // SAFETY: the caller's promise.
        behaviours_of(base, widget, type_rva).first().copied().unwrap_or(0)
    }
}

/// Every behaviour of the type on the item, in the list's order (as
/// [`behaviour_of`], which takes the first).
///
/// # Safety
/// As [`behaviour_of`].
pub(super) unsafe fn behaviours_of(base: usize, widget: u64, type_rva: usize) -> Vec<u64> {
    // SAFETY: every address here is `widget` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let Some(s) = SECTIONS.get() else {
            return Vec::new();
        };
        if !is_widget(widget) {
            return Vec::new();
        }
        // SAFETY: inside the image (a type id in `.data`, the getter's bytes matched).
        let type_id = ((base + type_rva) as *const u32).read_unaligned();
        if type_id == 0 {
            return Vec::new();
        }
        let Some(list) = behaviour_list(s, widget) else {
            BAD_BEHAVIOURS.fetch_add(1, Ordering::Relaxed);
            return Vec::new();
        };
        // Each entry passed `vtable_isa` in `behaviour_list`.
        list.into_iter().filter(|&b| class_is(b, type_id, BEHAVIOUR_BYTES)).collect()
    }
}

pub(super) static HOVER_SETS: AtomicU64 = AtomicU64::new(0);
pub(super) static DIMS: AtomicU64 = AtomicU64::new(0);
/// The item the mouse is on (0: none) and since when (the hover's latency).
pub(super) static GOAL: AtomicU64 = AtomicU64::new(0);
/// The mouse is on no item (the highlight goes off at the next look).
pub(super) static OFF_ITEMS: AtomicBool = AtomicBool::new(false);
/// A focus change within this long of ours is ours (not the keys').
pub(super) const STEP_WAIT_US: u64 = 300_000;
/// The hover's latency (mouse onto an item -> a look sees the focus there), ms.
pub(super) static LATENCY: Mutex<VecDeque<u32>> = Mutex::new(VecDeque::new());
pub(super) static NATIVE_FOCUS: AtomicU64 = AtomicU64::new(0);
pub(super) static NATIVE_REFUSED: AtomicU64 = AtomicU64::new(0);
pub(super) static BRANCH_DROPS: AtomicU64 = AtomicU64::new(0);

pub(super) fn note_latency(us: u64) {
    let mut l = lock(&LATENCY);
    if l.len() >= 256 {
        l.pop_front();
    }
    l.push_back((us / 1000).min(u64::from(u32::MAX)) as u32);
}

/// p50 and p95 of the latencies since the last call, ms (and the count).
pub(super) fn take_latency() -> (u32, u32, usize) {
    let mut l = lock(&LATENCY);
    let mut v: Vec<u32> = l.drain(..).collect();
    drop(l);
    if v.is_empty() {
        return (0, 0, 0);
    }
    v.sort_unstable();
    let at = |q: f32| v[((v.len() - 1) as f32 * q).round() as usize];
    (at(0.5), at(0.95), v.len())
}

/// The mouse really moved (a few pixels): the next frame's cursor manager
/// moves the focus to the item under it.
pub(super) static MOVES: AtomicU64 = AtomicU64::new(0);
pub(super) static MOVE_US: AtomicU64 = AtomicU64::new(0);

pub(super) fn mouse_moved(_pos: [f32; 2]) {
    MOVE_US.store(now_us(), Ordering::Relaxed);
    MOVES.fetch_add(1, Ordering::Relaxed);
}
