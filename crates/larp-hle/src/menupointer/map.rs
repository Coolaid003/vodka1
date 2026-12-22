//! The menu pointer: the world map's side bar and tab bar.

use super::*;

/// The world map's cursor behaviour (`uiMapCursorBehavior`, 0x170 bytes,
/// vtable `0x1461bae50`; the "MapInputHandler" of `crate::mapmouse`): slots
/// 0..2 and the ones noted, 0 (destructor) and 7 (its per-frame update), so
/// the map screen's widget tree is known while the map is open (holder
/// `+0x30`, widget `[holder + 0x10]`, the `UIMapViewNavigable` of `SCRN_Map`).
pub(super) const MAP_CURSOR_VTABLE: usize = 0x061b_ae50;
pub(super) const MAP_CURSOR_FIRST: [usize; 3] = [0x0232_2dc0, 0x022f_9850, 0x0232_28c0];
pub(super) const MAP_CURSOR_SLOTS: [(usize, usize); 2] = [(0, 0x0232_2dc0), (7, 0x0232_2ea0)];
pub(super) const MAP_CURSOR_BYTES: u64 = 0x170;
/// `rage__fwuiInputMessageMenuOption` (the D-pad right's message on the map:
/// `INPUT_MAP_MENU_RIGHT`, XML `MAP` context): its type id (joaat of the name,
/// read by `0x2a503a0`), and the name hash (`+0x38`, joaat as written) of the
/// map screen's hotkey that waits for it, `drillIn` (`SCRN_Map`:
/// ScriptEventOp `MAP_MENU`/`DRILL_IN`, enabled by
/// `UiMapDataProvider._isDrillInItemSelected`). A hotkey keeps the type it
/// waits for at `+0x98` and is on while `+0x3c` is 1 (its handler
/// `0x2331730` reads both).
pub(super) const MENU_OPTION_TYPE_ID: usize = 0x0696_98a0;
pub(super) const MENU_OPTION_TYPE_VALUE: u32 = 0x7099_428d;
pub(super) const DRILL_IN_NAME: u32 = 0xfdd3_fe36;
/// The map screen's `back` hotkey (on `SUB_Map`, the subscreen that also has
/// `drillIn`; XML `000028`: Message `rage__fwuiInputMessagePreAccept`,
/// ScriptEventOp `MAP_MENU`/`BACK`): its name hash (`+0x38`, joaat as
/// written) and the type id it waits for (`+0x98`, joaat of
/// `rage__fwuiInputMessagePreAccept` as written). Recorded with the pad
/// (ui-trace-a recording trecho 6, q16373): the D-pad left in the opened index
/// gives `Msg.PreAccept` (vt `0x6318110`); the dispatcher offers it to `exit`
/// (result 0: it waits for Back) and then to this hotkey (result 2), which
/// posts `MAP_MENU 8c9841b8 01 74864137` (BACK); the index closes and the
/// D-pad goes to the side bar again (q16451). Not `exit`/Back: that one is
/// `MenuExit`, which closes the map when no index is open.
pub(super) const BACK_NAME: u32 = 0x3741_8674;
pub(super) const PRE_ACCEPT_TYPE_VALUE: u32 = 0x234c_3672;

/// An item larger than this share of the canvas is the map itself, not the side bar.
pub(super) const MAP_ITEM_MAX_SHARE: f32 = 0.25;

/// The noting thunk of the map cursor's slots 0 (destructor) and 7 (update).
pub(super) unsafe extern "C" fn on_map_cursor(id: u32, this: u64) {
    if id == 0 {
        let _ = MAP_CURSOR.compare_exchange(this, 0, Ordering::AcqRel, Ordering::Relaxed);
        return;
    }
    MAP_CURSOR.store(this, Ordering::Release);
    MAP_CURSOR_SEEN.store(now_us().max(1), Ordering::Release);
}

/// What the map's UI covers, as shares of the client area (the mouse's
/// coordinates): the tab bar (the map's frame) and the side bar's items and
/// lists (per navigation root, from the looks).
pub(super) struct MapUi {
    pub(super) header: [f32; 4],
    pub(super) side: Vec<(u64, [f32; 4], u64)>,
    pub(super) at_us: u64,
}

pub(super) static MAP_UI: Mutex<MapUi> = Mutex::new(MapUi {
    header: [f32::NAN; 4],
    side: Vec::new(),
    at_us: 0,
});

/// A look at a map screen root publishes its side-bar rects (shares).
pub(super) fn map_publish_side(root: u64, rects: Vec<[f32; 4]>) {
    let now = now_us();
    let mut ui = lock(&MAP_UI);
    ui.side.retain(|(r, _, at)| *r != root && now.saturating_sub(*at) <= 300_000);
    ui.side.extend(rects.into_iter().filter(rect_ok).map(|r| (root, r, now)));
}

/// An item of the map screen that is the map itself (a large rect).
pub(super) fn map_item_is_map(canvas: &[f32; 4], rect: &[f32; 4]) -> bool {
    rect_ok(canvas) && rect_ok(rect) && rect[2] * rect[3] > MAP_ITEM_MAX_SHARE * canvas[2] * canvas[3]
}

/// The map screen's state between frames.
pub(super) struct MapScan {
    pub(super) top: u64,
    pub(super) header: u64,
    /// The map screen's `drillIn` hotkey (0: not found).
    pub(super) drill: u64,
    /// The `back` hotkey on the same subscreen as `drillIn` (0: not found).
    pub(super) back: u64,
    pub(super) roots: Vec<u64>,
    pub(super) at_us: u64,
    pub(super) logged_header: u64,
    pub(super) logged_roots: usize,
}

pub(super) static MAP_SCAN: Mutex<MapScan> = Mutex::new(MapScan {
    top: 0,
    header: 0,
    drill: 0,
    back: 0,
    roots: Vec::new(),
    at_us: 0,
    logged_header: u64::MAX,
    logged_roots: usize::MAX,
});
pub(super) static MAP_SIDE_FOCUS: AtomicU64 = AtomicU64::new(0);

/// One walk of the tree under `top` (breadth first, as [`scan_tab_header`]):
/// the first visible tab bar, the roots of the navigations found in the
/// widgets' behaviour lists (read with checks), deduplicated, and the
/// `drillIn` hotkey.
///
/// # Safety
/// `top` is title memory (its image, heaps or stacks) that no Rust value owns or borrows, of an
/// object alive for the call, as `crate::memcheck::read` requires; it is read only through the
/// checked [`rd`].
pub(super) unsafe fn map_tree_scan(base: usize, top: u64) -> (u64, Vec<u64>, u64, u64) {
    // SAFETY: every address here is `top` (the caller's promise) or read out of it through the
    // checked `rd`.
    unsafe {
        let Some(s) = SECTIONS.get() else {
            return (0, Vec::new(), 0, 0);
        };
        let mut header = 0;
        let mut drill = 0;
        let mut backs: Vec<u64> = Vec::new();
        let mut roots = Vec::new();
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
            if header == 0 && is_tab_header(w) && widget_visible(w) {
                header = w;
            }
            if let Some(list) = behaviour_list(s, w) {
                for b in list {
                    if is_nav(base, b)
                        && let Some(root) = root_of(base, b)
                        && !roots.contains(&root)
                    {
                        roots.push(root);
                    }
                    if drill == 0 && is_drill_in(base, b) {
                        drill = b;
                    }
                    if backs.len() < 8 && is_map_back(base, b) {
                        backs.push(b);
                    }
                }
            }
            if depth < 24 {
                queue.extend(child_widgets(w, 512).into_iter().map(|c| (c, depth + 1)));
            }
        }
        // Several subscreens of the map have a `back`; the one wanted is
        // `SUB_Map`'s, the holder `drillIn` sits on (checked reads inside
        // validated hotkeys).
        let back = if drill == 0 {
            0
        } else {
            // SAFETY: `drill` and each candidate were validated (0xa8 bytes readable).
            let holder = rd::<u64>(drill + NAV_HOLDER);
            backs.into_iter().find(|&e| rd::<u64>(e + NAV_HOLDER) == holder).unwrap_or(0)
        };
        (header, roots, drill, back)
    }
}

/// `b` is a live `uiScreenHotkeyBehavior` named `back` that waits for
/// `rage__fwuiInputMessagePreAccept` (class by vtable, 0xa8 bytes readable).
///
/// # Safety
/// `b` is title memory (its image, heaps or stacks) that no Rust value owns or borrows, of an
/// object alive for the call, as `crate::memcheck::read` requires; it is read only through the
/// checked [`rd`].
pub(super) unsafe fn is_map_back(base: usize, b: u64) -> bool {
    // SAFETY: every address here is `b` (the caller's promise) or read out of it through the
    // checked `rd`.
    unsafe {
        is_behaviour(base, b, HOTKEY_VTABLE, HOTKEY_BYTES)
            // SAFETY: checked reads inside the hotkey (0xa8 bytes).
            && rd::<u32>(b + HOTKEY_NAME) == BACK_NAME
            && rd::<u32>(b + HOTKEY_WANTS) == PRE_ACCEPT_TYPE_VALUE
    }
}

/// `b` is a live `uiScreenHotkeyBehavior` named `drillIn` that waits for
/// `MenuOption` (class by vtable, 0xa8 bytes readable).
///
/// # Safety
/// `b` is title memory (its image, heaps or stacks) that no Rust value owns or borrows, of an
/// object alive for the call, as `crate::memcheck::read` requires; it is read only through the
/// checked [`rd`].
pub(super) unsafe fn is_drill_in(base: usize, b: u64) -> bool {
    // SAFETY: every address here is `b` (the caller's promise) or read out of it through the
    // checked `rd`.
    unsafe {
        is_behaviour(base, b, HOTKEY_VTABLE, HOTKEY_BYTES)
            // SAFETY: checked reads inside the hotkey (0xa8 bytes).
            && rd::<u32>(b + HOTKEY_NAME) == DRILL_IN_NAME
            && rd::<u32>(b + HOTKEY_WANTS) == type_id_at(MENU_OPTION_TYPE_ID)
    }
}

/// A click on a side-bar item asks for the D-pad right's `MenuOption` once
/// the item has the focus: (item, since).
pub(super) static DRILL_PENDING: Mutex<Option<(u64, u64)>> = Mutex::new(None);
pub(super) static DRILLS: AtomicU64 = AtomicU64::new(0);
/// How long a click waits for the `drillIn` hotkey to be on (the map's
/// script enables it from the focused item, `_isDrillInItemSelected`).
pub(super) const DRILL_WAIT_US: u64 = 600_000;

/// The pending side-bar click: the `MenuOption` message to the `drillIn`
/// hotkey's own handler (slot 21, `0x2331730`), as `INPUT_MAP_MENU_RIGHT`
/// gives it, once the hotkey is on.
///
/// # Safety
/// The UI's owner thread, every call's bytes matched at install.
pub(super) unsafe fn map_drill_in(base: usize, drill: u64) {
    // SAFETY: every address here is `drill` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let Some((item, since)) = *lock(&DRILL_PENDING) else {
            return;
        };
        let now = now_us();
        if now.saturating_sub(since) > 2 * DRILL_WAIT_US {
            // An old click (the map closed meanwhile): dropped.
            *lock(&DRILL_PENDING) = None;
            return;
        }
        // The scan's hotkey, else one noted by its event handler.
        let hotkey = if is_drill_in(base, drill) {
            drill
        } else {
            HOT_LIVE.iter().map(|c| c.load(Ordering::Acquire)).find(|&h| h != 0 && is_drill_in(base, h)).unwrap_or(0)
        };
        // SAFETY: a checked read inside a validated hotkey.
        let on = hotkey != 0 && rd::<u8>(hotkey + HOTKEY_ON) == 1;
        if !on {
            if now.saturating_sub(since) > DRILL_WAIT_US {
                *lock(&DRILL_PENDING) = None;
                tracing::info!(
                    item = format_args!("{item:#x}"),
                    hotkey = format_args!("{hotkey:#x}"),
                    "menu pointer: map: side-bar click: the drillIn hotkey stayed off (the item has nothing to open), no MenuOption sent"
                );
            }
            return;
        }
        *lock(&DRILL_PENDING) = None;
        // SAFETY: the owner thread; a validated hotkey whose handler is checked inside.
        let result = hand_message(base, hotkey, rd::<u32>(hotkey + HOTKEY_WANTS), 0);
        DRILLS.fetch_add(1, Ordering::Relaxed);
        static LINES: AtomicU32 = AtomicU32::new(0);
        if LINES.fetch_add(1, Ordering::Relaxed) < 40 {
            tracing::info!(
                item = format_args!("{item:#x}"),
                hotkey = format_args!("{hotkey:#x}"),
                handled = ?result,
                waited_ms = now.saturating_sub(since) / 1000,
                "menu pointer: map: side-bar click: MenuOption handed to the drillIn hotkey's own handler (0x2331730, slot 21), as INPUT_MAP_MENU_RIGHT does"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// The map's side bar while its index is open (a test run, ui-trace
// trecho 2): after a drill-in the side bar's navigation goes `active=0` and
// the opened list's `active=1` (log 07:51:27.47); `roots` then skips the
// side bar, its rects stop being published, `map_ui_at` says no and
// `crate::mapmouse` turned the next six clicks on the icons into waypoints
// (07:51:28.02..30.26); the icon hovered last stayed lit. The title's way
// out is the one recorded with the pad (D-pad left, ui-trace-a recording trecho
// 6, q16373): `Msg.PreAccept` to `SUB_Map`'s `back` hotkey (`MAP_MENU`/
// `BACK`), after which the side bar has the D-pad again.
// ---------------------------------------------------------------------------

/// A map root looked at while it had the focus: its items and their rects
/// (shares of the window), kept so the side bar stays the mouse's while the
/// index has the focus.
pub(super) struct MapKept {
    pub(super) root: u64,
    pub(super) items: Vec<Item>,
    pub(super) shares: Vec<[f32; 4]>,
    pub(super) at_us: u64,
}

pub(super) static MAP_KEPT: Mutex<Vec<MapKept>> = Mutex::new(Vec::new());
/// A click on a side-bar icon while the index was open, after the `PreAccept`:
/// (side root, the icon, since).
pub(super) static EXIT_PENDING: Mutex<Option<(u64, Item, u64)>> = Mutex::new(None);
/// The index state last logged: (open, side root, list root).
pub(super) static INDEX_LOGGED: Mutex<(bool, u64, u64)> = Mutex::new((false, 0, 0));
pub(super) static INDEX_BACKS: AtomicU64 = AtomicU64::new(0);
/// How long a clicked icon waits for the side bar to be active again.
pub(super) const EXIT_WAIT_US: u64 = 1_500_000;

/// A focused look on the map: its root's items and rects (shares).
pub(super) fn map_keep_root(root: u64, items: &[Item], shares: Vec<[f32; 4]>) {
    let now = now_us();
    let mut kept = lock(&MAP_KEPT);
    kept.retain(|k| k.root != root);
    if kept.len() >= 8 {
        kept.remove(0);
    }
    kept.push(MapKept {
        root,
        items: items.to_vec(),
        shares,
        at_us: now,
    });
}

/// The map's index is open: no visible tab bar (its `Enabled` is
/// `!UiMapDataProvider._isMapIndexOpen`), a kept side root that is now
/// `active=0`, and another root of the screen `active=1` with the focus and
/// shown (the opened list). (open, side root, list root).
///
/// # Safety
/// The UI's owner thread.
pub(super) unsafe fn map_index_state(base: usize, header: u64, roots: &[u64]) -> (bool, u64, u64) {
    // SAFETY: every address here is `header`, `roots` (the caller's promise) or read out of it
    // through the checked `rd`, on the UI's owner thread (the title's own call or its per-frame
    // update), and the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let header_shown = header != 0 && is_tab_header(header) && widget_visible(header);
        let side = {
            let kept = lock(&MAP_KEPT);
            kept.iter()
                .filter(|k| roots.contains(&k.root) && is_nav(base, k.root))
                // SAFETY: a validated nav.
                .filter(|k| rd::<u8>(k.root + NAV_ACTIVE) == 0)
                .max_by_key(|k| k.at_us)
                .map_or(0, |k| k.root)
        };
        let list = roots
            .iter()
            .copied()
            .filter(|&r| r != side && is_nav(base, r))
            // SAFETY: validated navs.
            .find(|&r| rd::<u8>(r + NAV_ACTIVE) == 1 && rd::<u8>(r + NAV_HAS_FOCUS) != 0 && nav_widget(r).is_some_and(|x| widget_visible(x)))
            .unwrap_or(0);
        (!header_shown && side != 0 && list != 0, side, list)
    }
}

/// The navs' active / focus bytes for the log (validated navs, else 255).
///
/// # Safety
/// `nav` is title memory (its image, heaps or stacks) that no Rust value owns or borrows, of an
/// object alive for the call, as `crate::memcheck::read` requires; it is read only through the
/// checked [`rd`].
pub(super) unsafe fn nav_bytes(base: usize, nav: u64) -> (u8, u8) {
    // SAFETY: every address here is `nav` (the caller's promise) or read out of it through the
    // checked `rd`.
    unsafe {
        if is_nav(base, nav) {
            // SAFETY: a validated nav.
            (rd::<u8>(nav + NAV_ACTIVE), rd::<u8>(nav + NAV_HAS_FOCUS))
        } else {
            (255, 255)
        }
    }
}

/// Every frame with the map on (after [`map_frame`], before the looks): with
/// the index open, the side bar's rects stay published (for [`map_ui_at`] and
/// `crate::mapmouse`'s gate), its icons' hover is turned off, and a click on
/// an icon hands `PreAccept` to the `back` hotkey (the recorded D-pad left); once the
/// side bar is active again the icon gets the native focus and the
/// `MenuOption` to `drillIn` ([`map_drill_in`]), as a click does there.
///
/// # Safety
/// The UI's owner thread with its store locked, every call's bytes matched at install.
pub(super) unsafe fn map_index_frame(base: usize, st: &mut State) {
    // SAFETY: every address here is the title objects this look found (the caller's promise) or
    // read out of it through the checked `rd`, on the UI's owner thread (the title's own call or
    // its per-frame update), and the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let (header, roots, back) = {
            let scan = lock(&MAP_SCAN);
            (scan.header, scan.roots.clone(), scan.back)
        };
        // SAFETY: the caller's promise.
        let (open, side, list) = map_index_state(base, header, &roots);
        let now = now_us();
        {
            let mut logged = lock(&INDEX_LOGGED);
            if *logged != (open, side, list) {
                *logged = (open, side, list);
                static LINES: AtomicU32 = AtomicU32::new(0);
                if LINES.fetch_add(1, Ordering::Relaxed) < 60 {
                    let (side_active, side_focus) = nav_bytes(base, side);
                    let (list_active, list_focus) = nav_bytes(base, list);
                    tracing::info!(
                        open,
                        side = format_args!("{side:#x}"),
                        side_active,
                        side_focus,
                        list = format_args!("{list:#x}"),
                        list_active,
                        list_focus,
                        tab_bar_shown = header != 0 && widget_visible(header),
                        back_hotkey = format_args!("{back:#x}"),
                        "menu pointer: map: index state (open = no tab bar, side bar active=0, list active=1 with the focus)"
                    );
                }
            }
        }
        if open {
            let (items, shares) = {
                let kept = lock(&MAP_KEPT);
                kept.iter().find(|k| k.root == side).map_or((Vec::new(), Vec::new()), |k| (k.items.clone(), k.shares.clone()))
            };
            // The side bar stays the mouse's (no waypoint on its icons).
            map_publish_side(side, shares.clone());
            // Its icons' hover off (the side bar gets no look while inactive).
            let mut unlit = 0usize;
            for i in &items {
                // SAFETY: the owner thread; widgets of a kept look, class-tested inside.
                if hover_byte(base, i.widget).is_some_and(|b| b != 0) && set_hovered(base, i.widget, false) {
                    unlit += 1;
                }
                if st.hovered == i.widget {
                    st.hovered = 0;
                }
                if st.pointer == i.widget {
                    st.pointer = 0;
                }
            }
            if unlit != 0 {
                static LINES: AtomicU32 = AtomicU32::new(0);
                if LINES.fetch_add(1, Ordering::Relaxed) < 20 {
                    tracing::info!(side = format_args!("{side:#x}"), unlit, "menu pointer: map: index open: side-bar hover turned off (0x2a2fb80, false)");
                }
            }
            // A click on an icon: the recorded Esc path, then the drill-in.
            if CLICK_PENDING.load(Ordering::Relaxed) {
                let pos = [f32::from_bits(CLICK_POS_X.load(Ordering::Relaxed)), f32::from_bits(CLICK_POS_Y.load(Ordering::Relaxed))];
                let hit = items.iter().zip(shares.iter()).find(|(_, s)| contains(s, pos)).map(|(i, _)| *i);
                if let Some(item) = hit {
                    CLICK_PENDING.store(false, Ordering::Relaxed);
                    // Checked again right before: never a PreAccept with the index closed.
                    // SAFETY: the owner thread.
                    let (still_open, side_now, list_now) = map_index_state(base, header, &roots);
                    let back_ok = is_map_back(base, back);
                    // SAFETY: a checked read inside a validated hotkey.
                    let back_on = back_ok && rd::<u8>(back + HOTKEY_ON) == 1;
                    let (side_active, side_focus) = nav_bytes(base, side_now);
                    let (list_active, list_focus) = nav_bytes(base, list_now);
                    let result = if still_open && side_now == side && back_on {
                        // SAFETY: the owner thread; a validated hotkey whose handler is checked inside.
                        hand_message(base, back, PRE_ACCEPT_TYPE_VALUE, 0)
                    } else {
                        None
                    };
                    if result == Some(2) {
                        INDEX_BACKS.fetch_add(1, Ordering::Relaxed);
                        *lock(&EXIT_PENDING) = Some((side, item, now));
                    }
                    let why = if !still_open || side_now != side {
                        "nothing done: the index is not open any more"
                    } else if !back_ok {
                        "nothing done: no back hotkey on the drillIn subscreen"
                    } else if !back_on {
                        "nothing done: the back hotkey is off"
                    } else if result == Some(2) {
                        "PreAccept taken: waiting for the side bar to be active again"
                    } else {
                        "PreAccept not taken by the back hotkey"
                    };
                    static LINES: AtomicU32 = AtomicU32::new(0);
                    if LINES.fetch_add(1, Ordering::Relaxed) < 40 {
                        tracing::info!(
                            item = format_args!("{:#x}", item.widget),
                            index = item.index,
                            side = format_args!("{side:#x}"),
                            side_active,
                            side_focus,
                            list = format_args!("{list_now:#x}"),
                            list_active,
                            list_focus,
                            back_hotkey = format_args!("{back:#x}"),
                            back_on,
                            handled = ?result,
                            why,
                            "menu pointer: map: click on a side-bar icon with the index open: Msg.PreAccept to the back hotkey's own handler (slot 21, as the D-pad left: MAP_MENU BACK)"
                        );
                    }
                }
            }
        }
        // After the PreAccept: the side bar active again, then focus + drill-in.
        let pending = *lock(&EXIT_PENDING);
        if let Some((side_root, item, since)) = pending {
            let (side_active, side_focus) = nav_bytes(base, side_root);
            if side_active == 1 {
                *lock(&EXIT_PENDING) = None;
                let chosen = CHOSEN_ROOT.load(Ordering::Relaxed);
                let from = if chosen != side_root && nav_bytes(base, chosen).1 != 0 && nav_bytes(base, chosen).1 != 255 {
                    chosen
                } else {
                    0
                };
                // SAFETY: the owner thread; a live nav and an item of its last look.
                let ok = is_nav(base, item.leaf) && focus_across(base, from, side_root, &item);
                if ok {
                    MAP_SIDE_FOCUS.fetch_add(1, Ordering::Relaxed);
                    *lock(&DRILL_PENDING) = Some((item.widget, now_us()));
                }
                let (open_now, _, list_now) = map_index_state(base, header, &roots);
                let (list_active, list_focus) = nav_bytes(base, list_now);
                static LINES: AtomicU32 = AtomicU32::new(0);
                if LINES.fetch_add(1, Ordering::Relaxed) < 40 {
                    tracing::info!(
                        item = format_args!("{:#x}", item.widget),
                        index = item.index,
                        side = format_args!("{side_root:#x}"),
                        side_active,
                        side_focus,
                        index_open = open_now,
                        list = format_args!("{list_now:#x}"),
                        list_active,
                        list_focus,
                        focused = ok,
                        waited_ms = now.saturating_sub(since) / 1000,
                        "menu pointer: map: after the PreAccept the side bar is active again: focus put on the icon natively (0x232e8a0/0x232ed00), MenuOption to drillIn next"
                    );
                }
            } else if now.saturating_sub(since) > EXIT_WAIT_US {
                *lock(&EXIT_PENDING) = None;
                tracing::info!(
                    item = format_args!("{:#x}", item.widget),
                    side = format_args!("{side_root:#x}"),
                    side_active,
                    side_focus,
                    "menu pointer: map: after the PreAccept the side bar stayed inactive (1.5 s): no focus, no drill-in"
                );
            }
        }
    }
}

/// The map closed: nothing kept from it.
pub(super) fn map_index_forget() {
    lock(&MAP_KEPT).clear();
    *lock(&EXIT_PENDING) = None;
    *lock(&INDEX_LOGGED) = (false, 0, 0);
}

// ---------------------------------------------------------------------------
// The pause menu's tab bar on every page (a test run: the bar was only
// handled from a screen whose navigation had the focus; the REGISTRO page's
// list never has it, so its clicks were never looked at).
// ---------------------------------------------------------------------------

/// The map's frame (the UI's owner thread, after its queue drain): finds the
/// screen's tree from the map's cursor behaviour, its tab bar and its
/// navigations (every ~0.25 s), takes a click or the wheel that lands on the
/// tab bar (`0x2a2eb70`, as LB/RB), and returns the navigation roots for the
/// looks (the side bar's hover and clicks, [`tick`]).
///
/// # Safety
/// From the UI's per-frame update only, every call's bytes matched at install.
pub(super) unsafe fn map_frame(base: usize) -> Vec<u64> {
    // SAFETY: every address here is the title objects this look found (the caller's promise) or
    // read out of it through the checked `rd`, on the UI's owner thread (the title's own call or
    // its per-frame update), and the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let cursor = MAP_CURSOR.load(Ordering::Acquire);
        if !is_behaviour(base, cursor, MAP_CURSOR_VTABLE, MAP_CURSOR_BYTES) {
            return Vec::new();
        }
        let now = now_us();
        let mut scan = lock(&MAP_SCAN);
        if now.saturating_sub(scan.at_us) > 500_000 || !is_widget(scan.top) {
            // SAFETY: checked reads: the behaviour's holder and its widget.
            let widget = {
                let holder = rd::<u64>(cursor + NAV_HOLDER);
                if ptr_ok(holder) { rd::<u64>(holder + 0x10) } else { 0 }
            };
            if !is_widget(widget) {
                return Vec::new();
            }
            scan.top = top_widget(widget);
            (scan.header, scan.roots, scan.drill, scan.back) = map_tree_scan(base, scan.top);
            scan.at_us = now;
            if scan.header != scan.logged_header || scan.roots.len() != scan.logged_roots {
                scan.logged_header = scan.header;
                scan.logged_roots = scan.roots.len();
                static LINES: AtomicU32 = AtomicU32::new(0);
                if LINES.fetch_add(1, Ordering::Relaxed) < 40 {
                    // SAFETY: the owner thread; a header by its class (or 0: nothing read).
                    let tabs = tab_header_items(base, scan.header);
                    let list: Vec<String> = tabs.iter().map(|(i, w, r)| format!("{i}:{w:#x}@{r:?}")).collect();
                    let roots: Vec<String> = scan
                        .roots
                        .iter()
                        .map(|&r| {
                            // SAFETY: validated navs (active byte, child count).
                            let (active, kids) = (rd::<u8>(r + NAV_ACTIVE), rd::<u16>(r + NAV_CHILD_COUNT));
                            let shown = nav_widget(r).is_some_and(|x| widget_visible(x));
                            format!("{r:#x}(active={active},children={kids},shown={shown})")
                        })
                        .collect();
                    tracing::info!(
                        cursor = format_args!("{cursor:#x}"),
                        top = format_args!("{:#x}", scan.top),
                        header = format_args!("{:#x}", scan.header),
                        drill_in_hotkey = format_args!("{:#x}", scan.drill),
                        back_hotkey = format_args!("{:#x}", scan.back),
                        tabs = tabs.len(),
                        tab_list = %list.join(" "),
                        nav_roots = %roots.join(" "),
                        "menu pointer: map screen (tree from uiMapCursorBehavior): tab bar = rage__fwuiTabHeaderControl (click/wheel: 0x2a2eb70), side bar = the navigations' items (hover/click: native focus)"
                    );
                }
            }
        }
        let top = scan.top;
        let header = scan.header;
        let drill = scan.drill;
        let roots = scan.roots.clone();
        drop(scan);
        // SAFETY: the owner thread; validated widgets.
        let canvas = widget_rect(base, top);
        let bar = if header != 0 && is_tab_header(header) && widget_visible(header) {
            note_tab_bar(header);
            // SAFETY: as above.
            widget_rect(base, header)
        } else {
            [f32::NAN; 4]
        };
        {
            let mut ui = lock(&MAP_UI);
            ui.header = share_of(&canvas, &tab_band(&bar));
            ui.at_us = now;
        }
        // A side-bar click waiting for its `MenuOption`.
        // SAFETY: the caller's promise.
        map_drill_in(base, drill);
        roots
    }
}
