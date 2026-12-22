//! The menu pointer: several screens and panels at once: which one has the input, and the focus across them.

use super::*;

/// The root the window's thread works against (the latest focused screen).
pub(super) static CHOSEN_ROOT: AtomicU64 = AtomicU64::new(0);

/// The map's cursor behaviour seen updating (0: none) and when.
pub(super) static MAP_CURSOR: AtomicU64 = AtomicU64::new(0);
pub(super) static MAP_CURSOR_SEEN: AtomicU64 = AtomicU64::new(0);
/// The map's cursor behaviour updated this recently: the map screen is up.
pub(super) const MAP_CURSOR_FRESH_US: u64 = 300_000;
/// The world map is open, its cursor behaviour updating, and this part is on.
pub(super) fn map_on() -> bool {
    BASE.load(Ordering::Relaxed) != 0
        && crate::mapmouse::is_map_open_now()
        && MAP_CURSOR.load(Ordering::Relaxed) != 0
        && now_us().saturating_sub(MAP_CURSOR_SEEN.load(Ordering::Relaxed)) <= MAP_CURSOR_FRESH_US
}

/// A rect in UI coordinates as a share of the canvas (the mouse's space).
pub(super) fn share_of(canvas: &[f32; 4], r: &[f32; 4]) -> [f32; 4] {
    if !rect_ok(canvas) || !rect_ok(r) {
        return [f32::NAN; 4];
    }
    [(r[0] - canvas[0]) / canvas[2], (r[1] - canvas[1]) / canvas[3], r[2] / canvas[2], r[3] / canvas[3]]
}

/// The screens worked against: `root` with (usable) or without the focus.
///
/// # Safety
/// `root` is title memory (its image, heaps or stacks) that no Rust value owns or borrows, of
/// an object alive for the call, as `crate::memcheck::read` requires (a navigation of a look,
/// on the UI's owner thread).
pub(super) unsafe fn note_root(root: u64, usable: bool, has_focus: bool, focused: u64, items: usize, now: u64) {
    // SAFETY: every address here is `root` or a cached screen's root (navigations of earlier looks
    // on this thread), read through the checked `rd` (`input_layer_of`).
    unsafe {
        let mut cache = lock(&CACHE);
        let before = CHOSEN_ROOT.load(Ordering::Relaxed);
        if usable {
            let entry = CacheRoot {
                root,
                focused,
                at_us: now,
                // A focus the layer itself gave (`focus_across`) is not "the
                // screen took the focus last" in the tie below.
                since_us: if focus_by_us(root, now) { 0 } else { now },
            };
            match cache.iter_mut().find(|c| c.root == root) {
                Some(c) => {
                    if c.focused != entry.focused {
                        CACHE_GEN.fetch_add(1, Ordering::Relaxed);
                    }
                    c.focused = entry.focused;
                    c.at_us = entry.at_us;
                }
                None => {
                    CACHE_GEN.fetch_add(1, Ordering::Relaxed);
                    if cache.len() >= 8 {
                        cache.remove(0);
                    }
                    cache.push(entry);
                }
            }
        } else {
            cache.retain(|c| c.root != root);
        }
        cache.retain(|c| now.saturating_sub(c.at_us) < CACHE_FRESH_US);
        // A cached screen whose widget is hidden now (a subscreen of another
        // tab, still in the cache) is not chosen (Progress: one frame on
        // the hidden Log's root).
        let base = BASE.load(Ordering::Relaxed);
        let hidden = |r: u64| is_nav(base, r) && nav_widget(r).is_some_and(|w| !widget_visible(w));
        let mut chosen = cache.iter().filter(|c| c.root == root || !hidden(c.root)).max_by_key(|c| c.at_us).map_or(0, |c| c.root);
        // Two screens with the focus at once in different input contexts (
        //, PROGRESS: the tiles of the map's page and the Stats
        // list it opened swapped 502 times in 6 s, the clicks went to the tile
        // under the list): the input goes to one only. The one whose input
        // context's top layer holds it wins; else the one that took the focus
        // last (the screen opened on top); in doubt the current one stays.
        if usable && before != 0 && chosen == root && root != before && cache.iter().any(|c| c.root == before) {
            // SAFETY: checked reads only (`rd` through `crate::memcheck`).
            let (a, b) = (input_layer_of(before), input_layer_of(root));
            if let (Some(old), Some(new)) = (a, b)
                && old.0 != new.0
            {
                let since = |r: u64| cache.iter().find(|c| c.root == r).map_or(0, |c| c.since_us);
                let take_new = if old.2 != new.2 { new.2 } else { since(root) > since(before) };
                let (kept, aside) = if take_new { (root, before) } else { (before, root) };
                chosen = kept;
                *lock(&SET_ASIDE) = (aside, now);
                let mut last = lock(&SET_ASIDE_LOGGED);
                if *last != (kept, aside) {
                    *last = (kept, aside);
                    static LINES: AtomicU32 = AtomicU32::new(0);
                    if LINES.fetch_add(1, Ordering::Relaxed) < 40 {
                        let (ka, kb) = if take_new { (new, old) } else { (old, new) };
                        tracing::info!(
                            kept = format_args!("{kept:#x}"),
                            kept_context = format_args!("{:#x}", ka.0),
                            kept_top_layer = format_args!("{:08x}", ka.1),
                            kept_in_top_layer = ka.2,
                            set_aside = format_args!("{aside:#x}"),
                            aside_context = format_args!("{:#x}", kb.0),
                            aside_top_layer = format_args!("{:08x}", kb.1),
                            aside_in_top_layer = kb.2,
                            why = if ka.2 != kb.2 { "the kept screen is in its context's top layer, the other not" } else if take_new { "both in their top layers: the one that took the focus last" } else { "both in their top layers: the current one took the focus last or at once" },
                            "menu pointer: two screens with the focus in different input contexts: the input goes to one (layer stack: screen + 0x1f8, +0x5c depth, +0x60 entries)"
                        );
                    }
                }
            }
        }
        if chosen != before {
            CHOSEN_ROOT.store(chosen, Ordering::Relaxed);
            CACHE_GEN.fetch_add(1, Ordering::Relaxed);
            let why = if usable {
                "this screen has the focus"
            } else if !has_focus {
                "the old screen lost the focus"
            } else {
                "the old screen has no focused item"
            };
            tracing::info!(
                from = format_args!("{before:#x}"),
                to = format_args!("{chosen:#x}"),
                why,
                looked_at = format_args!("{root:#x}"),
                items,
                "menu pointer: root switched"
            );
        }
    }
}

/// The screen's input context: inside the screen's widget (`UIScreen`,
/// `uiSubscreenSwitcher`) at `+0x1f8` (measured: 401 dispatches of ui-trace
/// and a recording, `ctx - root` = 0x1f8 every time), vtable
/// `0x619e180` (built by `0x58696b0`; slot 4 its event handler `0x583f9b0`,
/// checked at install). Its layer stack, as the dispatcher `0x22beda0` walks
/// it (top first): `+0x5c` depth, `+0x60` entries, an entry's `-8` the
/// layer widget's name hash. Widgets: `+0x134` name hash.
pub(super) const CTX_IN_SCREEN: u64 = 0x1f8;
pub(super) const CTX_VTABLE: usize = 0x0619_e180;
pub(super) const CTX_HANDLER_SLOT: usize = 4;
pub(super) const CTX_HANDLER: usize = 0x0583_f9b0;
pub(super) const CTX_DEPTH: u64 = 0x5c;
pub(super) const CTX_STACK: u64 = 0x60;
pub(super) const WIDGET_NAME: u64 = 0x134;
pub(super) static CTX_OK: AtomicBool = AtomicBool::new(false);
/// A screen with the focus that lost the input to another: (root, when).
pub(super) static SET_ASIDE: Mutex<(u64, u64)> = Mutex::new((0, 0));
pub(super) static SET_ASIDE_LOGGED: Mutex<(u64, u64)> = Mutex::new((0, 0));

/// The input context of the screen that holds `root`'s widget, its top
/// layer's name hash, and whether that layer holds the root: (context, top
/// layer, in it). `None`: no context found or its stack unreadable.
///
/// # Safety
/// Checked reads only.
pub(super) unsafe fn input_layer_of(root: u64) -> Option<(u64, u32, bool)> {
    // SAFETY: every address here is `root` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let base = BASE.load(Ordering::Relaxed) as u64;
        if base == 0 || !CTX_OK.load(Ordering::Relaxed) {
            return None;
        }
        let mut at = nav_widget(root)?;
        let mut names = Vec::new();
        let mut ctx = 0;
        for _ in 0..48 {
            if !is_widget(at) {
                break;
            }
            // SAFETY: checked reads (`rd` through `crate::memcheck`) of a widget.
            {
                names.push(rd::<u32>(at + WIDGET_NAME));
                if rd::<u64>(at + CTX_IN_SCREEN) == base + CTX_VTABLE as u64 {
                    ctx = at + CTX_IN_SCREEN;
                    break;
                }
                at = rd::<u64>(at + WIDGET_PARENT);
            }
        }
        if ctx == 0 {
            return None;
        }
        // SAFETY: checked reads inside a context found by its vtable.
        {
            let depth = rd::<u32>(ctx + CTX_DEPTH);
            let stack = rd::<u64>(ctx + CTX_STACK);
            if depth == 0 || depth > 64 || !ptr_ok(stack) {
                return None;
            }
            let entry = rd::<u64>(stack + u64::from(depth - 1) * 8);
            if !ptr_ok(entry) {
                return None;
            }
            let top = rd::<u32>(entry - 8);
            Some((ctx, top, top != 0 && names.contains(&top)))
        }
    }
}

/// `root` lost the input to a screen of another input context (fresh).
pub(super) fn root_set_aside(root: u64, now: u64) -> bool {
    let (aside, at) = *lock(&SET_ASIDE);
    aside == root && CHOSEN_ROOT.load(Ordering::Relaxed) != root && now.saturating_sub(at) < CACHE_FRESH_US
}

/// The screens without the focus seen lately: (root, its visible items, its
/// canvas, when scanned). Rescanned at most every [`UNFOCUSED_FRESH_US`].
pub(super) static UNFOCUSED: Mutex<Vec<(u64, Vec<Item>, [f32; 4], u64)>> = Mutex::new(Vec::new());
pub(super) const UNFOCUSED_FRESH_US: u64 = 250_000;
/// The items of the screens without the focus, as shares of the window
/// (the focused screen's click leaves a click on them to their look).
pub(super) static UNFOCUSED_RECTS: Mutex<Vec<(u64, [f32; 4], u64)>> = Mutex::new(Vec::new());
pub(super) static CROSS_FOCUS: AtomicU64 = AtomicU64::new(0);

/// The click (share of the window) lands on an item of a screen without the focus.
pub(super) fn click_on_unfocused(pos: [f32; 2]) -> bool {
    let now = now_us();
    lock(&UNFOCUSED_RECTS).iter().any(|(_, r, at)| now.saturating_sub(*at) <= 2 * UNFOCUSED_FRESH_US && contains(r, pos))
}

/// The title's focus moved from the screen that has it (`from`, 0: none
/// known) to `target` in another screen: what the D-pad's move between
/// panels does (`0x232e8a0` on the branch that loses it, then `0x232ed00` on
/// the target's list), here between two navigation roots of the page. The
/// item's own focus event follows (the map's `IndexListItem`, the REGISTRO
/// page's `BRIEF_*`: the page answers as to the keys).
///
/// # Safety
/// The UI's owner thread, live navs, the calls' bytes matched at install.
pub(super) unsafe fn focus_across(base: usize, from: u64, target_root: u64, target: &Item) -> bool {
    // SAFETY: every address here is `from`, `target_root`, `target` (the caller's promise) or read
    // out of it through the checked `rd`, on the UI's owner thread (the title's own call or its
    // per-frame update), and the title's functions at `base`, whose bytes matched at install.
    unsafe {
        // SAFETY: the caller's promise; navs validated inside each call.
        {
            // The target first (Log: `0x232ed00` refused a list in
            // transition after the old screen's focus was dropped, so no screen
            // had it and the hover gave it back to the screen underneath, every
            // frame): active (`+0x3c`), ready (`+0x1a8`), the item's widget visible.
            // The world map's side bar keeps its measured path (`map_index_frame`).
            let guarded = !map_on();
            let ready = is_nav(base, target_root)
                && rd::<u8>(target_root + NAV_ACTIVE) == 1
                && is_nav(base, target.leaf)
                && rd::<u32>(target.leaf + NAV_READY) != 0
                && widget_visible(target.widget);
            if guarded && !ready {
                NATIVE_REFUSED.fetch_add(1, Ordering::Relaxed);
                CROSS_REFUSED_EARLY.fetch_add(1, Ordering::Relaxed);
                return false;
            }
            let dropping = from != 0 && from != target_root;
            // Where the old screen's focus was, to give it back if the target refuses.
            let back_at = if dropping && guarded {
                let w = focused_widget(base, from);
                let r = widget_rect(base, w);
                (w != 0 && rect_ok(&r)).then(|| centre(&r))
            } else {
                None
            };
            if dropping {
                drop_branch_focus(base, from);
            }
            let took = focus_nearest(base, target.leaf, centre(&target.rect));
            LAST_STEP_US.store(now_us(), Ordering::Relaxed);
            let now_focused = focused_widget(base, target_root);
            let ok = now_focused == target.widget;
            if ok {
                NATIVE_FOCUS.fetch_add(1, Ordering::Relaxed);
                CROSS_FOCUS.fetch_add(1, Ordering::Relaxed);
                note_focus_by_us(target_root);
            } else {
                NATIVE_REFUSED.fetch_add(1, Ordering::Relaxed);
                if let Some(p) = back_at {
                    // The old screen gets its focus back where it was (`0x232ed00`).
                    let back = focus_nearest(base, from, p);
                    let restored = focused_widget(base, from);
                    note_focus_by_us(from);
                    CROSS_GIVEN_BACK.fetch_add(1, Ordering::Relaxed);
                    static LINES: AtomicU32 = AtomicU32::new(0);
                    if LINES.fetch_add(1, Ordering::Relaxed) < 40 {
                        tracing::info!(
                            from_root = format_args!("{from:#x}"),
                            to_root = format_args!("{target_root:#x}"),
                            item = format_args!("{:#x}", target.widget),
                            back,
                            restored = format_args!("{restored:#x}"),
                            "menu pointer: the target list refused the focus (0x232ed00): the old screen got it back where it was"
                        );
                    }
                }
            }
            let _ = took;
            ok
        }
    }
}

/// Cross-screen focus moves refused before anything was dropped (target not
/// ready), and the times the old screen got its focus back.
pub(super) static CROSS_REFUSED_EARLY: AtomicU64 = AtomicU64::new(0);
pub(super) static CROSS_GIVEN_BACK: AtomicU64 = AtomicU64::new(0);
pub(super) static CROSS_NOT_SAME_CONTEXT: AtomicU64 = AtomicU64::new(0);

/// The roots the layer itself gave the focus to lately: (root, when). Such a
/// focus does not count as "the screen that took the focus last" in
/// [`note_root`] (Log: the grid under the opened list won the tie
/// because the layer had just given it the focus back).
pub(super) static FOCUS_BY_US: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
pub(super) const FOCUS_BY_US_FRESH_US: u64 = 1_000_000;

pub(super) fn note_focus_by_us(root: u64) {
    let now = now_us();
    let mut list = lock(&FOCUS_BY_US);
    list.retain(|&(r, at)| r != root && now.saturating_sub(at) < FOCUS_BY_US_FRESH_US);
    if list.len() >= 16 {
        list.remove(0);
    }
    list.push((root, now));
}

pub(super) fn focus_by_us(root: u64, now: u64) -> bool {
    lock(&FOCUS_BY_US).iter().any(|&(r, at)| r == root && now.saturating_sub(at) < FOCUS_BY_US_FRESH_US)
}

/// Whether the mouse may move the focus from the screen that has it
/// (`chosen`, 0: none) to `root`, a screen without it: never to a screen
/// set aside for another input context ([`root_set_aside`]); only within the
/// same input context as `chosen`, and only to a screen in its context's top
/// layer ([`input_layer_of`]): the D-pad's move between panels (`0x2330070`)
/// never leaves one screen's tree. `Err` = why not.
///
/// # Safety
/// Checked reads only.
pub(super) unsafe fn may_focus_across(chosen: u64, root: u64, now: u64) -> Result<(), &'static str> {
    // SAFETY: every address here is `chosen`, `root` (the caller's promise) or read out of it
    // through the checked `rd`, on the UI's owner thread (the title's own call or its per-frame
    // update), and the title's functions at `base`, whose bytes matched at install.
    unsafe {
        if root_set_aside(root, now) {
            return Err("the screen was set aside for another input context");
        }
        // SAFETY: the caller's promise (checked reads).
        let (target, from) = (input_layer_of(root), if chosen != 0 { input_layer_of(chosen) } else { None });
        if let Some(t) = target
            && !t.2
        {
            return Err("the screen is not in its input context's top layer");
        }
        if let (Some(t), Some(f)) = (target, from)
            && t.0 != f.0
        {
            return Err("the screen is in another input context than the focused one");
        }
        Ok(())
    }
}

/// A click's accept on an item: its selectable gets the message its own
/// handler waits for (`+0x98`), as from the pad's A; else its activation.
/// (selectable, kind, message, handled, fallback results).
///
/// # Safety
/// The UI's owner thread, a live item, the calls' bytes matched at install.
pub(super) unsafe fn accept_item(base: usize, widget: u64) -> (u64, &'static str, u32, Option<u32>, Option<(u32, u32)>) {
    // SAFETY: every address here is `widget` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        // SAFETY: the caller's promise; checked reads.
        {
            let (sel, kind) = selectable_of(base, widget);
            let message = if sel != 0 { rd::<u32>(sel + 0x98) } else { 0 };
            let handed = if sel != 0 { hand_message(base, sel, message, 0) } else { None };
            let fallback = if handed.is_none() || handed == Some(0) {
                let f = accept_with(base, widget, 8);
                Some((f.2, f.3))
            } else {
                None
            };
            (sel, kind, message, handed, fallback)
        }
    }
}

/// A look at a screen without the focus: its items (scanned at most every
/// ~0.25 s), the map's side-bar rects, and the mouse: a real move onto one
/// of its items or a click on one moves the title's focus there
/// ([`focus_across`]); the click then does what it does in a focused list
/// (the map's side bar: `MenuOption` to `drillIn`; elsewhere the item's accept).
///
/// # Safety
/// The UI's owner thread (or the nav's own call), every call's bytes matched at install.
pub(super) unsafe fn unfocused_look(base: usize, st: &mut State, root: u64, slot: usize) {
    // SAFETY: every address here is `root` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let now = now_us();
        let cached = lock(&UNFOCUSED)
            .iter()
            .find(|(r, _, _, at)| *r == root && now.saturating_sub(*at) < UNFOCUSED_FRESH_US)
            .map(|(_, items, canvas, _)| (items.clone(), *canvas));
        let (items, canvas) = match cached {
            Some(c) => c,
            None => {
                // SAFETY: the caller's promise.
                let roots = roots(base, root);
                let Some(r) = roots.first() else {
                    lock(&UNFOCUSED).retain(|(x, _, _, _)| *x != root);
                    return;
                };
                let items: Vec<Item> = r.items.iter().filter(|i| widget_visible(i.widget)).copied().collect();
                let mut list = lock(&UNFOCUSED);
                list.retain(|(x, _, _, at)| *x != root && now.saturating_sub(*at) < 10 * UNFOCUSED_FRESH_US);
                if list.len() >= 16 {
                    list.remove(0);
                }
                list.push((root, items.clone(), r.canvas, now));
                (items, r.canvas)
            }
        };
        note_root(root, false, false, 0, items.len(), now);
        if !menu_on() || (frame_live() && !FROM_FRAME.with(Cell::get)) {
            return;
        }
        let on_map = map_on();
        // The screen that has the focus now.
        let chosen = CHOSEN_ROOT.load(Ordering::Relaxed);
        // Only a screen of the focused one's input context, in its top layer,
        // not set aside (Log: the Progress's grid under the list it
        // opened took the focus back every frame). Its items are then not the
        // mouse's: their rects go, so a click there stays the focused screen's.
        // The world map's side bar keeps its measured path.
        if !on_map
            && chosen != root
            // SAFETY: checked reads only.
            && let Err(why) = may_focus_across(chosen, root, now)
        {
            lock(&UNFOCUSED_RECTS).retain(|(x, _, _)| *x != root);
            CROSS_NOT_SAME_CONTEXT.fetch_add(1, Ordering::Relaxed);
            static LAST: Mutex<(u64, u64)> = Mutex::new((0, 0));
            let mut last = lock(&LAST);
            if *last != (chosen, root) {
                *last = (chosen, root);
                static LINES: AtomicU32 = AtomicU32::new(0);
                if LINES.fetch_add(1, Ordering::Relaxed) < 40 {
                    tracing::info!(
                        focused_root = format_args!("{chosen:#x}"),
                        root = format_args!("{root:#x}"),
                        why,
                        "menu pointer: a screen without the focus is not the mouse's (input context / top layer / set aside): no focus move to it"
                    );
                }
            }
            return;
        }
        let ours: Vec<Item> = items.into_iter().filter(|i| !on_map || !map_item_is_map(&canvas, &i.rect)).collect();
        {
            let shares: Vec<[f32; 4]> = ours.iter().map(|i| share_of(&canvas, &i.rect)).collect();
            let mut rects = lock(&UNFOCUSED_RECTS);
            rects.retain(|(x, _, at)| *x != root && now.saturating_sub(*at) <= 2 * UNFOCUSED_FRESH_US);
            rects.extend(shares.iter().copied().filter(rect_ok).map(|r| (root, r, now)));
            if on_map {
                map_publish_side(root, shares);
            }
        }
        if ours.is_empty() {
            return;
        }
        // The screen that has the focus now (validated), to drop it from.
        // SAFETY: a checked read of a validated nav.
        let from = if chosen != root && is_nav(base, chosen) && rd::<u8>(chosen + NAV_HAS_FOCUS) != 0 {
            chosen
        } else {
            0
        };
        let hit_at = |pos: [f32; 2]| ui_point(&canvas, pos).and_then(|p| ours.iter().find(|i| contains(&i.rect, p)).copied());
        let moves = MOVES.load(Ordering::Relaxed);
        let moved = moves != st.seen[slot].moves_seen;
        st.seen[slot].moves_seen = moves;
        let click_pos = [f32::from_bits(CLICK_POS_X.load(Ordering::Relaxed)), f32::from_bits(CLICK_POS_Y.load(Ordering::Relaxed))];
        let clicked = if CLICK_PENDING.load(Ordering::Relaxed) { hit_at(click_pos) } else { None };
        if clicked.is_some() {
            CLICK_PENDING.store(false, Ordering::Relaxed);
        }
        let pos = [f32::from_bits(POS_X.load(Ordering::Relaxed)), f32::from_bits(POS_Y.load(Ordering::Relaxed))];
        let hovered = if moved && !HOVER_SUSPENDED.load(Ordering::Relaxed) { hit_at(pos) } else { None };
        let Some(item) = clicked.or(hovered) else {
            return;
        };
        let cause = match (clicked.is_some(), on_map) {
            (true, true) => "click on the map's side bar (its list without the focus)",
            (true, false) => "click on a list without the focus",
            (false, true) => "hover on the map's side bar (its list without the focus)",
            (false, false) => "hover on a list without the focus",
        };
        // SAFETY: the caller's promise; live navs and items of this look.
        let ok = focus_across(base, from, root, &item);
        if ok && on_map {
            MAP_SIDE_FOCUS.fetch_add(1, Ordering::Relaxed);
        }
        let mut accepted = None;
        if clicked.is_some() && ok {
            if on_map {
                // The side bar's click: `MenuOption` to `drillIn` once it is on.
                *lock(&DRILL_PENDING) = Some((item.widget, now_us()));
            } else {
                // SAFETY: the owner thread; a live item.
                accepted = Some(accept_item(base, item.widget));
                ACCEPTED.fetch_add(1, Ordering::Relaxed);
            }
        }
        static LINES: AtomicU32 = AtomicU32::new(0);
        if LINES.fetch_add(1, Ordering::Relaxed) < 80 {
            tracing::info!(
                cause,
                ok,
                from_root = format_args!("{from:#x}"),
                to_root = format_args!("{root:#x}"),
                item = format_args!("{:#x}", item.widget),
                index = item.index,
                accept = ?accepted.map(|(sel, kind, msg, handled, fallback)| (format!("{sel:#x}"), kind, format!("{msg:#x}"), handled, fallback)),
                "menu pointer: focus moved to a list without it: 0x232e8a0 on the screen that had it, then 0x232ed00 (the D-pad's move between panels)"
            );
        }
    }
}

/// A screen as the last look saw it.
#[derive(Clone)]
pub(super) struct CacheRoot {
    pub(super) root: u64,
    pub(super) focused: u64,
    pub(super) at_us: u64,
    /// When this screen came into the cache with the focus (its focus gain).
    pub(super) since_us: u64,
}

pub(super) static CACHE: Mutex<Vec<CacheRoot>> = Mutex::new(Vec::new());
/// Bumped when a look sees another focused item or another screen.
pub(super) static CACHE_GEN: AtomicU64 = AtomicU64::new(0);
pub(super) const CACHE_FRESH_US: u64 = 3_000_000;
