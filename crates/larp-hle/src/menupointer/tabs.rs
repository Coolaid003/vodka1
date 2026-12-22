//! The menu pointer: the tab bars and tab controls: click and wheel.

use super::*;

pub(super) const CONTROL_TYPE_ID: usize = 0x0686_8fb8;
pub(super) const CONTROL_VTABLE: usize = 0x061b_a3e0;
pub(super) const TAB_APPLY: usize = 0x0232_be50;
pub(super) const TAB_APPLY_CODE: [u8; 12] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x39, 0x91, 0x90, 0x02, 0x00];
/// The tab control's previous / next (LB / RB).
pub(super) const TAB_PREV: usize = 0x0232_be00;
pub(super) const TAB_PREV_CODE: [u8; 12] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x8b, 0xb9, 0x90, 0x02, 0x00, 0x00];
pub(super) const TAB_NEXT: usize = 0x0232_bdb0;
pub(super) const TAB_NEXT_CODE: [u8; 12] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x8b, 0x81, 0x88, 0x02, 0x00, 0x00];
pub(super) const CONTROL_BYTES: u64 = 0x2d8;
pub(super) const TAB_HEADER_TYPE_ID: usize = 0x0697_5dc8;
pub(super) const TAB_ITEM_TYPE_ID: usize = 0x0697_5b80;
pub(super) const TAB_SELECT: usize = 0x02a2_eb70;
pub(super) const TAB_SELECT_CODE: [u8; 19] = [
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x38, 0x48, 0x89, 0xce, 0x48, 0x8b, 0x89, 0x30, 0x03, 0x00, 0x00,
];
pub(super) const TAB_NEXT_VISIBLE: usize = 0x02a2_ea40;
pub(super) const TAB_NEXT_VISIBLE_CODE: [u8; 15] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xcb, 0x48];
pub(super) const TAB_PREV_VISIBLE: usize = 0x02a2_ead0;
pub(super) const TAB_PREV_VISIBLE_CODE: [u8; 15] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xcf, 0x48];
/// The tab bar's own input object, the one LB/RB reach (recorded:
/// ui-trace-a recording trecho 5, q14735: `ItemNavigatePage dx=1` is delivered
/// as a kind-1 item to `0x137fc7ca8` = header `0x137fc7ad0` + 0x1d8, vtable
/// `0x6314fe0` (class hash `0x60153ffa`), result 2; inside it the header's
/// select (from `0x2a2e8fc`) and `MAP_MENU 5c38eb29 01` (the page change);
/// next the layers are `[SUB_Brief, SCRN_Main]` and the D-pad reaches
/// `SP_Index`. Measured (Progress menu): header `0x137c41690`,
/// object `0x137c41868`, the same + 0x1d8). Its slot 21 `0x2a26ce0`: the
/// message IsA `[obj + 0x90]` (msg slot 0), `+0x3c` on, the header's
/// `+0x153` (enabled) 1, then `0x2a26700`: the message's type (msg slot 2)
/// against `[0x6969bb8]` (joaat `rage__fwuiInputMessageItemNavigate`, as
/// written) gives the step from the i8 at `+0x10`; `0x2a261a0` selects.
pub(super) const TAB_INPUT_OFFSET: u64 = 0x1d8;
pub(super) const TAB_INPUT_VTABLE: usize = 0x0631_4fe0;
pub(super) const TAB_INPUT_HANDLER: usize = 0x02a2_6ce0;
pub(super) const TAB_INPUT_HANDLER_CODE: [u8; 15] = [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x38, 0x8b, 0x81, 0x90, 0x00, 0x00, 0x00];
pub(super) const TAB_INPUT_WANTS: u64 = 0x90;
pub(super) const NAV_MESSAGE_TYPE_ID: usize = 0x0696_9bb8;
pub(super) const NAV_MESSAGE_TYPE_VALUE: u32 = 0xcdf9_7b9d;
pub(super) const HEADER_BYTES: u64 = 0x350;
pub(super) const HEADER_ITEMS: u64 = 0x310;
pub(super) const HEADER_INDEX: u64 = 0x33c;
pub(super) const HEADER_CHANGING: u64 = 0x34d;
pub(super) static MAP_TAB_CLICKS: AtomicU64 = AtomicU64::new(0);
/// The tab bar known now (a `rage__fwuiTabHeaderControl` seen visible) and
/// when it was last searched for.
pub(super) static TAB_BAR: Mutex<(u64, u64)> = Mutex::new((0, 0));

/// A tab bar seen visible by a look or by the map's frame.
pub(super) fn note_tab_bar(header: u64) {
    let mut bar = lock(&TAB_BAR);
    if bar.0 != header {
        bar.0 = header;
        static LINES: AtomicU32 = AtomicU32::new(0);
        if LINES.fetch_add(1, Ordering::Relaxed) < 40 {
            tracing::info!(header = format_args!("{header:#x}"), "menu pointer: tab bar known (clicks and wheel on it on every page)");
        }
    }
}

/// Every frame with a menu on: the tab bar's clicks and wheel, whatever page
/// is shown and whether its list has the focus. The bar is the one known
/// (still a visible tab bar), else searched for (every ~0.25 s) under the
/// top widgets of the screens' navigations and of the visible hotkeys.
///
/// # Safety
/// The UI's per-frame update only, every call's bytes matched at install.
pub(super) unsafe fn tab_bar_frame(base: usize, roots: &[u64]) {
    // SAFETY: every address here is `roots` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let now = now_us();
        let mut header = lock(&TAB_BAR).0;
        if !(is_tab_header(header) && widget_visible(header)) {
            header = 0;
            let searched = lock(&TAB_BAR).1;
            // Not found lately: searched again at most every second (a page
            // without a bar must not walk the whole tree each 0.25 s).
            if now.saturating_sub(searched) < 1_000_000 {
                return;
            }
            lock(&TAB_BAR).1 = now;
            let mut tops: Vec<u64> = Vec::new();
            let navs = roots.iter().copied().filter_map(|x| nav_widget(x));
            let hotkeys = HOT_LIVE
                .iter()
                .map(|c| c.load(Ordering::Acquire))
                .filter(|&h| h != 0 && is_behaviour(base, h, HOTKEY_VTABLE, HOTKEY_BYTES))
                .filter_map(|x| nav_widget(x))
                .filter(|&w| widget_visible(w));
            for w in navs.chain(hotkeys) {
                let t = top_widget(w);
                if !tops.contains(&t) {
                    tops.push(t);
                }
            }
            if let Some(h) = tops.iter().find_map(|&t| scan_tab_header(t)) {
                note_tab_bar(h);
                header = h;
            }
            if header == 0 {
                return;
            }
        }
        // SAFETY: the owner thread; a header by its class.
        let (canvas, bar) = (widget_rect(base, top_widget(header)), widget_rect(base, header));
        if !rect_ok(&bar) {
            return;
        }
        // A click on the bar (a tab or its arrows), the title's way.
        if CLICK_PENDING.load(Ordering::Relaxed) {
            let pos = [f32::from_bits(CLICK_POS_X.load(Ordering::Relaxed)), f32::from_bits(CLICK_POS_Y.load(Ordering::Relaxed))];
            if let Some(p) = ui_point(&canvas, pos).filter(|p| contains(&tab_band(&bar), *p)) {
                CLICK_PENDING.store(false, Ordering::Relaxed);
                // A click in the band's margin hits the tab above or below it.
                let in_rect = contains(&bar, p);
                let p = into_bar(&bar, p);
                // SAFETY: the owner thread; the header checked by class inside.
                let hit = tab_header_hit(base, header, p);
                let (from, to, done) = match &hit {
                    // SAFETY: as above.
                    Some(h) => tab_header_select(base, header, h),
                    None => (-1, -1, false),
                };
                if done {
                    MAP_TAB_CLICKS.fetch_add(1, Ordering::Relaxed);
                    ACCEPTED.fetch_add(1, Ordering::Relaxed);
                }
                static LINES: AtomicU32 = AtomicU32::new(0);
                if LINES.fetch_add(1, Ordering::Relaxed) < 60 {
                    let what = match hit {
                        Some(TabHit::Tab(_)) => "tab",
                        Some(TabHit::Prev) => "previous arrow",
                        Some(TabHit::Next) => "next arrow",
                        None => "the bar, no tab nor arrow",
                    };
                    tracing::info!(
                        header = format_args!("{header:#x}"),
                        what,
                        from,
                        to,
                        done,
                        on_map = map_on(),
                        in_bar_rect = in_rect,
                        bar = ?bar,
                        "menu pointer: click on the tab bar (any page): 0x2a2eb70(header, index) (not done: same tab or a change running)"
                    );
                }
            }
        }
        // The wheel over the bar: previous / next tab.
        if WHEEL_STEPS.load(Ordering::Relaxed) != 0 {
            let pos = [f32::from_bits(POS_X.load(Ordering::Relaxed)), f32::from_bits(POS_Y.load(Ordering::Relaxed))];
            if ui_point(&canvas, pos).is_some_and(|p| contains(&tab_band(&bar), p)) {
                let wheel = WHEEL_STEPS.swap(0, Ordering::Relaxed);
                let hit = if wheel > 0 { TabHit::Prev } else { TabHit::Next };
                // SAFETY: the owner thread.
                let (from, to, done) = tab_header_select(base, header, &hit);
                static LINES: AtomicU32 = AtomicU32::new(0);
                if LINES.fetch_add(1, Ordering::Relaxed) < 20 {
                    tracing::info!(wheel, from, to, done, "menu pointer: wheel over the tab bar (any page): 0x2a2ead0/0x2a2ea40 then 0x2a2eb70");
                }
            }
        }
    }
}

/// The tab bar's click band: its layout rect and half its height above and
/// below., Settings: the click on "CONTROL SCHEME"
/// came at UI (682.7, 229.9), inside that tab's x (408..899) but 5.9 below the
/// bar's layout rect [160, 152, 1816, 72] (bottom 224), on what the player
/// sees as the tab; nothing of the pages sits that close (the Settings list
/// starts at 348, the map's side bar well below its bar at 56..144.5).
pub(super) fn tab_band(bar: &[f32; 4]) -> [f32; 4] {
    let m = 0.5 * bar[3];
    [bar[0], bar[1] - m, bar[2], bar[3] + 2.0 * m]
}

/// A point of the band moved into the bar's rect (same x).
pub(super) fn into_bar(bar: &[f32; 4], p: [f32; 2]) -> [f32; 2] {
    [p[0], p[1].clamp(bar[1] + 1.0, bar[1] + bar[3] - 1.0)]
}

/// Accepts the item the title's way: its selectable's (or tab's) activation
/// `0x232cc00(behaviour, 0x200)` (cursor click, as the message handler does
/// for code 1), and `8` (the pad's accept) if that did nothing.
///
/// # Safety
/// The UI's owner thread, a live item, the calls' bytes matched at install.
pub(super) unsafe fn accept(base: usize, item: u64) -> (u64, &'static str, u32, u32) {
    // SAFETY: every address here is `item` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        // SAFETY: the caller's promise.
        accept_with(base, item, 8)
    }
}

/// The tab under `p` (UI coordinates): (tab selectable, its widget, rect).
///
/// # Safety
/// Every tab of `tabs` is title memory (its image, heaps or stacks) that no Rust value owns or
/// borrows, of an object alive for the call, as `crate::memcheck::read` requires.
pub(super) unsafe fn tab_at(base: usize, tabs: &[(u64, u64)], p: [f32; 2]) -> Option<(u64, u64, [f32; 4])> {
    // SAFETY: every address here is a tab of `tabs` (the caller's promise) or its widget.
    unsafe {
        for &(t, w) in tabs {
            if !is_behaviour(base, t, TAB_VTABLE, BEHAVIOUR_BYTES) || !widget_visible(w) {
                continue;
            }
            // SAFETY: the owner thread (callers), a validated widget.
            let rect = widget_rect(base, w);
            if contains(&rect, p) {
                return Some((t, w, rect));
            }
        }
        None
    }
}

/// The tab control under `top` (walking the widget tree as [`scan_tabs`]):
/// (behaviour, widget).
///
/// # Safety
/// As [`scan_tabs`].
pub(super) unsafe fn scan_control(base: usize, top: u64) -> Option<(u64, u64)> {
    // SAFETY: every address here is `top` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let mut stack = std::collections::VecDeque::from([(top, 0usize)]);
        let mut seen = 0usize;
        while let Some((w, depth)) = stack.pop_front() {
            seen += 1;
            if seen > 40_000 {
                break;
            }
            // Only widgets by the title's class test get here or into the stack.
            if !is_widget(w) {
                continue;
            }
            // SAFETY: the caller's promise; a widget, its list read with checks.
            let c = behaviour_of(base, w, CONTROL_TYPE_ID);
            if c != 0 && is_behaviour(base, c, CONTROL_VTABLE, CONTROL_BYTES) && widget_visible(w) {
                return Some((c, w));
            }
            if depth >= 24 {
                continue;
            }
            stack.extend(child_widgets(w, 512).into_iter().map(|c| (c, depth + 1)));
        }
        None
    }
}

/// The tab headers of a control's widget: the first level below it (up to 6
/// deep) with exactly `count` visible widgets with a rect, in x order [I: the
/// headers are not tied to the index in the data read so far].
///
/// # Safety
/// As [`scan_tabs`].
pub(super) unsafe fn tab_headers(base: usize, control_widget: u64, count: usize) -> Vec<u64> {
    // SAFETY: every address here is `control_widget` (the caller's promise) or read out of it
    // through the checked `rd`, on the UI's owner thread (the title's own call or its per-frame
    // update), and the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let mut level = vec![control_widget];
        for _ in 0..6 {
            let mut next = Vec::new();
            for &w in &level {
                next.extend(child_widgets(w, 256));
            }
            let mut shown: Vec<(f32, u64)> = next
                .iter()
                .filter(|&&w| widget_visible(w))
                // SAFETY: as above.
                .map(|&w| (widget_rect(base, w), w))
                .filter(|(r, _)| rect_ok(r))
                .map(|(r, w)| (r[0], w))
                .collect();
            if count > 1 && shown.len() == count {
                shown.sort_by(|a, b| a.0.total_cmp(&b.0));
                return shown.into_iter().map(|(_, w)| w).collect();
            }
            if next.is_empty() {
                break;
            }
            level = next;
        }
        Vec::new()
    }
}

/// The tab selectables under the screen's top widget, found by walking the
/// widget tree (children: count `+0x16c`, array `+0x170`, as `0x2a2c660`
/// walks them) and asking each widget for a tab selectable (`0x0c80c30` by
/// the tab's type id): (behaviour, widget).
///
/// # Safety
/// The UI's owner thread, a live widget, the calls' bytes matched at install.
pub(super) unsafe fn scan_tabs(base: usize, top: u64) -> Vec<(u64, u64)> {
    // SAFETY: every address here is `top` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let mut out = Vec::new();
        let mut stack = vec![(top, 0usize)];
        let mut seen = 0usize;
        while let Some((w, depth)) = stack.pop() {
            seen += 1;
            if seen > 4000 {
                break;
            }
            if !is_widget(w) {
                continue;
            }
            // SAFETY: the caller's promise; a widget, its list read with checks.
            let t = behaviour_of(base, w, TAB_TYPE_ID);
            if t != 0 && is_behaviour(base, t, TAB_VTABLE, BEHAVIOUR_BYTES) {
                out.push((t, w));
            }
            if depth >= 24 {
                continue;
            }
            stack.extend(child_widgets(w, 512).into_iter().map(|c| (c, depth + 1)));
        }
        out
    }
}

/// A `rage__fwuiTabHeaderControl` (the Settings' tab bar): a widget by the
/// class test, of the header's class by its IsA, 0x350 bytes readable.
///
/// # Safety
/// `w` is title memory (its image, heaps or stacks) that no Rust value owns or borrows, of an
/// object alive for the call, as `crate::memcheck::read` requires; it is read only through the
/// checked [`rd`].
pub(super) unsafe fn is_tab_header(w: u64) -> bool {
    // SAFETY: every address here is `w` (the caller's promise) or read out of it through the
    // checked `rd`.
    unsafe {
        is_widget(w) && class_is(w, type_id_at(TAB_HEADER_TYPE_ID), HEADER_BYTES)
    }
}

/// The visible tab header under `top` (breadth first, as [`scan_control`]).
///
/// # Safety
/// `top` is title memory (its image, heaps or stacks) that no Rust value owns or borrows, of an
/// object alive for the call, as `crate::memcheck::read` requires; it is read only through the
/// checked [`rd`].
pub(super) unsafe fn scan_tab_header(top: u64) -> Option<u64> {
    // SAFETY: every address here is `top` (the caller's promise) or read out of it through the
    // checked `rd`.
    unsafe {
        let mut queue = VecDeque::from([(top, 0usize)]);
        let mut seen = 0usize;
        while let Some((w, depth)) = queue.pop_front() {
            seen += 1;
            if seen > 40_000 {
                break;
            }
            if !is_widget(w) {
                continue;
            }
            if is_tab_header(w) && widget_visible(w) {
                return Some(w);
            }
            if depth < 24 {
                queue.extend(child_widgets(w, 512).into_iter().map(|c| (c, depth + 1)));
            }
        }
        None
    }
}

/// The header's tabs as the title indexes them (`0x2a2f040`, `0x2a2ea40`):
/// the children of the container `[[header + 0x310] + 8]`, index = position
/// in that array; only visible `rage__fwuiTabItemControl`s with a rect are
/// returned, with (index, widget, rect).
///
/// # Safety
/// The UI's owner thread, the rect call's bytes matched at install.
pub(super) unsafe fn tab_header_items(base: usize, header: u64) -> Vec<(i32, u64, [f32; 4])> {
    // SAFETY: every address here is `header` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let Some(s) = SECTIONS.get() else {
            return Vec::new();
        };
        if !is_tab_header(header) {
            return Vec::new();
        }
        let item_type = type_id_at(TAB_ITEM_TYPE_ID);
        // SAFETY: checked reads.
        {
            let container = tab_header_container(header);
            if container == 0 {
                return Vec::new();
            }
            let n = rd::<i32>(container + 0x16c).clamp(0, 64) as u64;
            let list = rd::<u64>(container + 0x170);
            if n == 0 || !heap_object(s, list, n * 8) {
                return Vec::new();
            }
            let mut out = Vec::new();
            for i in 0..n {
                let t = rd::<u64>(list + i * 8);
                if !widget_visible(t) || !class_is(t, item_type, WIDGET_BYTES) {
                    continue;
                }
                let r = widget_rect(base, t);
                if rect_ok(&r) {
                    out.push((i as i32, t, r));
                }
            }
            out
        }
    }
}

/// Where a click on the tab bar lands: a tab (its index), or the bar's
/// left / right arrow zone (the visible siblings of the header in its parent,
/// `ICON_left`/`PAN_ClickableLeft` and the right ones, to its left or right
/// on the same row).
pub(super) enum TabHit {
    Tab(i32),
    Prev,
    Next,
}

/// # Safety
/// As [`tab_header_items`].
pub(super) unsafe fn tab_header_hit(base: usize, header: u64, p: [f32; 2]) -> Option<TabHit> {
    // SAFETY: every address here is `header` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        // SAFETY: the caller's promise.
        let items = tab_header_items(base, header);
        if let Some(&(i, _, _)) = items.iter().find(|(_, _, r)| contains(r, p)) {
            return Some(TabHit::Tab(i));
        }
        // SAFETY: as above.
        let bar = widget_rect(base, header);
        if !rect_ok(&bar) {
            return None;
        }
        // The arrows beside the bar (the Settings: siblings of the header) or
        // beside the tabs' container inside it (the map's `header_tab_group`:
        // `ICON_Left`/`PAN_ClickableLeft` and the right ones are siblings of
        // `STACK_TabGroups` in `GRD_TabGroup`).
        // SAFETY: checked reads.
        let container = tab_header_container(header);
        // SAFETY: as above.
        let tabs_rect = if container != 0 { widget_rect(base, container) } else { [f32::NAN; 4] };
        // SAFETY: a checked read.
        let parent = rd::<u64>(header + WIDGET_PARENT);
        let mut levels = vec![(header, parent, bar)];
        if container != 0 && rect_ok(&tabs_rect) {
            // SAFETY: a checked read.
            levels.push((container, rd::<u64>(container + WIDGET_PARENT), tabs_rect));
        }
        for (own, parent, bar) in levels {
            for sib in child_widgets(parent, 16) {
                if sib == own || !widget_visible(sib) {
                    continue;
                }
                // SAFETY: as above.
                let r = widget_rect(base, sib);
                let same_row = rect_ok(&r) && r[1] < bar[1] + bar[3] && r[1] + r[3] > bar[1];
                if same_row && contains(&r, p) {
                    if r[0] + r[2] <= bar[0] + 1.0 {
                        return Some(TabHit::Prev);
                    }
                    if r[0] >= bar[0] + bar[2] - 1.0 {
                        return Some(TabHit::Next);
                    }
                }
            }
        }
        None
    }
}

/// The widget holding the header's tabs (`[[header + 0x310] + 8]`, as
/// `0x2a2c040` reads it), or 0.
///
/// # Safety
/// The UI's owner thread.
pub(super) unsafe fn tab_header_container(header: u64) -> u64 {
    // SAFETY: every address here is `header` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let Some(s) = SECTIONS.get() else {
            return 0;
        };
        if !is_tab_header(header) {
            return 0;
        }
        // SAFETY: checked reads of a header by its class.
        {
            let holder = rd::<u64>(header + HEADER_ITEMS);
            if !heap_object(s, holder, 0x10) {
                return 0;
            }
            let container = rd::<u64>(holder + 8);
            if is_widget(container) { container } else { 0 }
        }
    }
}

pub(super) static TAB_SELECTS: AtomicU64 = AtomicU64::new(0);

/// Selects a tab of the header the title's way (`0x2a2eb70(header, index,
/// forward)`; prev/next: the index from `0x2a2ead0`/`0x2a2ea40` first, as the
/// LB/RB handler). Nothing while a change runs (`+0x34d` = 2) or on the
/// current tab. (from, to, done).
///
/// # Safety
/// The UI's owner thread, the calls' bytes matched at install.
pub(super) unsafe fn tab_header_select(base: usize, header: u64, hit: &TabHit) -> (i32, i32, bool) {
    // SAFETY: every address here is `header` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        if !is_tab_header(header) {
            return (-1, -1, false);
        }
        type IndexFn = unsafe extern "C" fn(u64) -> i32;
        type SelectFn = unsafe extern "C" fn(u64, i32, u8);
        // SAFETY: the caller's promise; a header by its class (0x350 bytes readable).
        {
            let from = rd::<i32>(header + HEADER_INDEX);
            if rd::<u8>(header + HEADER_CHANGING) == 2 {
                return (from, from, false);
            }
            let to = match *hit {
                TabHit::Tab(i) => i,
                TabHit::Prev => std::mem::transmute::<usize, IndexFn>(base + TAB_PREV_VISIBLE)(header),
                TabHit::Next => std::mem::transmute::<usize, IndexFn>(base + TAB_NEXT_VISIBLE)(header),
            };
            if to < 0 || to == from {
                return (from, to, false);
            }
            let forward = match *hit {
                TabHit::Tab(i) => i > from,
                TabHit::Prev => false,
                TabHit::Next => true,
            };
            // The pad's way first: `ItemNavigatePage` to the bar's own input
            // object, one step now, the rest one per frame ([`tab_page_frame`]).
            let step = tab_page_step(base, header, if forward { 1 } else { -1 });
            match step {
                Some(2) => {
                    TAB_SELECTS.fetch_add(1, Ordering::Relaxed);
                    let now_index = rd::<i32>(header + HEADER_INDEX);
                    *lock(&TAB_PAGE_PENDING) = (now_index != to).then(|| (header, to, now_us(), 1));
                    tab_page_log(header, from, to, now_index, 1, step, "first step");
                    (from, to, true)
                }
                Some(r) => {
                    // The bar's object refused (off, or the bar disabled): nothing
                    // forced past the title's own refusal.
                    tab_page_log(header, from, to, from, 1, Some(r), "refused by the bar's input object: no change");
                    (from, to, false)
                }
                None => {
                    // No input object of build 1.0.2.1 at +0x1d8: the header's select.
                    std::mem::transmute::<usize, SelectFn>(base + TAB_SELECT)(header, to, u8::from(forward));
                    TAB_SELECTS.fetch_add(1, Ordering::Relaxed);
                    tab_page_log(header, from, to, rd::<i32>(header + HEADER_INDEX), 0, None, "no input object: 0x2a2eb70(header, index) directly");
                    (from, to, true)
                }
            }
        }
    }
}

/// The tab bar's input objects can be driven (bytes of 1.0.2.1 checked at install).
pub(super) static TAB_PAGE_OK: AtomicBool = AtomicBool::new(false);
/// A click several tabs away: (header, target index, since, steps sent).
pub(super) static TAB_PAGE_PENDING: Mutex<Option<(u64, i32, u64, u32)>> = Mutex::new(None);
pub(super) const TAB_PAGE_WAIT_US: u64 = 2_000_000;

/// `rage__fwuiInputMessageItemNavigatePage` as the bar's handler reads it:
/// slot 0 IsA (yes for the type the object waits for), slot 2 its type
/// (`ItemNavigate`), the step at `+0x10` (i8 x, `+0x11` y). `+0x08..+0x10`
/// stay 0 (other message kinds' fields the handler tests first).
#[repr(C)]
pub(super) struct NavPageMessage {
    pub(super) vtable: *const usize,
    pub(super) zero: [u8; 8],
    pub(super) dx: i8,
    pub(super) dy: i8,
    pub(super) pad: [u8; 6],
    pub(super) wanted: u32,
    pub(super) nav_type: u32,
}

pub(super) unsafe extern "C" fn nav_page_is(this: *const NavPageMessage, type_id: *const u32) -> u8 {
    // SAFETY: `this` is the message object we built for this call and `type_id` the title's
    // pointer argument.
    unsafe {
        // SAFETY: called by the title's handler with our message and a type id.
        u8::from(!type_id.is_null() && *type_id == (*this).wanted)
    }
}

pub(super) unsafe extern "C" fn nav_page_id(this: *const NavPageMessage, out: *mut u32) -> *mut u32 {
    // SAFETY: `this` is the message object we built for this call and `out` the title's out
    // pointer.
    unsafe {
        if !out.is_null() {
            // SAFETY: the caller's out parameter (a type id).
            *out = (*this).wanted;
        }
        out
    }
}

pub(super) unsafe extern "C" fn nav_page_type(this: *const NavPageMessage, out: *mut u32) -> *mut u32 {
    // SAFETY: `this` is the message object we built for this call and `out` the title's out
    // pointer.
    unsafe {
        if !out.is_null() {
            // SAFETY: the caller's out parameter (a type id).
            *out = (*this).nav_type;
        }
        out
    }
}

pub(super) static NAV_PAGE_VTABLE: LazyLock<[usize; 8]> = LazyLock::new(|| {
    let none = message_none as *const () as usize;
    [
        nav_page_is as *const () as usize,
        nav_page_id as *const () as usize,
        nav_page_type as *const () as usize,
        none,
        none,
        none,
        none,
        none,
    ]
});

/// One LB/RB step (`dx` = -1 / +1) through the bar's own input object
/// (header `+0x1d8`, vtable `0x6314fe0`, slot 21 `0x2a26ce0`). `None`: no
/// such object (or its bytes not 1.0.2.1's); else the handler's result
/// (2 = taken, the header changes tab and the page follows).
///
/// # Safety
/// The UI's owner thread, a header by its class.
pub(super) unsafe fn tab_page_step(base: usize, header: u64, dx: i8) -> Option<u32> {
    // SAFETY: every address here is `header` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        if !TAB_PAGE_OK.load(Ordering::Relaxed) || !is_tab_header(header) {
            return None;
        }
        let obj = header + TAB_INPUT_OFFSET;
        // SAFETY: inside the header (0x350 bytes, class-checked); the vtable's
        // slot 21 read only once the vtable is the one checked at install.
        {
            if rd::<u64>(obj) != (base + TAB_INPUT_VTABLE) as u64 || rd::<u64>((base + TAB_INPUT_VTABLE + 21 * 8) as u64) != (base + TAB_INPUT_HANDLER) as u64 {
                return None;
            }
            let msg = NavPageMessage {
                vtable: NAV_PAGE_VTABLE.as_ptr(),
                zero: [0; 8],
                dx,
                dy: 0,
                pad: [0; 6],
                wanted: rd::<u32>(obj + TAB_INPUT_WANTS),
                nav_type: type_id_at(NAV_MESSAGE_TYPE_ID),
            };
            type HandleFn = unsafe extern "C" fn(u64, *const NavPageMessage) -> u32;
            Some(std::mem::transmute::<usize, HandleFn>(base + TAB_INPUT_HANDLER)(obj, &msg))
        }
    }
}

pub(super) fn tab_page_log(header: u64, from: i32, to: i32, now: i32, steps: u32, result: Option<u32>, what: &str) {
    static LINES: AtomicU32 = AtomicU32::new(0);
    if LINES.fetch_add(1, Ordering::Relaxed) < 80 {
        tracing::info!(
            header = format_args!("{header:#x}"),
            input_object = format_args!("{:#x}", header + TAB_INPUT_OFFSET),
            from,
            to,
            index_now = now,
            steps,
            handled = ?result,
            what,
            "menu pointer: tab click: ItemNavigatePage to the bar's own input object (slot 21 0x2a26ce0), as LB/RB"
        );
    }
}

/// A tab click several tabs away: one more step per frame once the last
/// change ended (`+0x34d` not 2), until the target or 2 s.
///
/// # Safety
/// The UI's owner thread, every call's bytes matched at install.
pub(super) unsafe fn tab_page_frame(base: usize) {
    // SAFETY: every address here is the title objects this look found (the caller's promise) or
    // read out of it through the checked `rd`, on the UI's owner thread (the title's own call or
    // its per-frame update), and the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let Some((header, to, since, steps)) = *lock(&TAB_PAGE_PENDING) else {
            return;
        };
        if !is_tab_header(header) || now_us().saturating_sub(since) > TAB_PAGE_WAIT_US || steps >= 16 {
            *lock(&TAB_PAGE_PENDING) = None;
            tab_page_log(header, -1, to, -1, steps, None, "dropped: the bar is gone or 2 s passed");
            return;
        }
        // SAFETY: a header by its class (0x350 bytes readable).
        let (now_index, changing) = (rd::<i32>(header + HEADER_INDEX), rd::<u8>(header + HEADER_CHANGING));
        if now_index == to {
            *lock(&TAB_PAGE_PENDING) = None;
            tab_page_log(header, -1, to, now_index, steps, Some(2), "target reached");
            return;
        }
        if changing == 2 {
            return;
        }
        // SAFETY: the caller's promise.
        let result = tab_page_step(base, header, if to > now_index { 1 } else { -1 });
        if result == Some(2) {
            *lock(&TAB_PAGE_PENDING) = Some((header, to, since, steps + 1));
        } else {
            *lock(&TAB_PAGE_PENDING) = None;
            tab_page_log(header, -1, to, now_index, steps + 1, result, "next step refused: stopped");
        }
    }
}
