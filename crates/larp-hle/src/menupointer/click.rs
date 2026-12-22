//! The menu pointer: click to accept, values (arrows, bars) and dragging a bar.

use super::*;

pub(super) const SEL_TYPE_ID: usize = 0x0686_8c70;
pub(super) const TAB_TYPE_ID: usize = 0x0686_9000;
/// The selectable's activation (`0x232cc00(this, flags)`): what its message
/// handler (slot 21, `0x232c680`) calls once the message is its accept:
/// flags `0x200` for a cursor click (code 1), `8` for the pad's accept; it
/// checks `+0x58 & 2` and "can activate" (`0x2329df0`), then `0x2329e60`.
/// The tab's selectable (slot 21 `0x2329b40`) ends in the same `0x2329e60`.
pub(super) const ACTIVATE: usize = 0x0232_cc00;
pub(super) const ACTIVATE_CODE: [u8; 12] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xcf, 0x48, 0x8b];
pub(super) const RANGED_SET: usize = 0x0233_6600;
pub(super) const RANGED_SET_CODE: [u8; 12] = [0x56, 0x48, 0x83, 0xec, 0x20, 0xc5, 0xfb, 0x10, 0x81, 0xc0, 0x00, 0x00];
pub(super) const ADJ_TYPE_ID: usize = 0x0686_7ff0;
pub(super) const ADJ_MESSAGE_TYPE: usize = 0x0233_3060;
pub(super) const ADJ_MESSAGE_TYPE_CODE: [u8; 10] = [0x89, 0xc8, 0x4c, 0x89, 0xc1, 0xf6, 0xc2, 0x01, 0x74, 0x07];
/// The message handlers (slot 21) we hand our message to: selectable,
/// hotkey, tab selectable, adjustable. A behaviour whose slot 21 is another
/// function is not given a message.
pub(super) const HANDLERS: [usize; 4] = [0x0232_c680, 0x0233_1730, 0x0232_9b40, 0x0233_2a60];
pub(super) const HANDLER_CODES: [[u8; 8]; 4] = [
    [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53],
    [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57],
    [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57],
    [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30, 0x48],
];
pub(super) const ACCEPT_TYPE_ID: usize = 0x0696_97a0;
pub(super) const RESET_SINGLE_TYPE_ID: usize = 0x0696_9860;
pub(super) const HOTKEY_NAME: u64 = 0x38;
pub(super) const HOTKEY_ON: u64 = 0x3c;
pub(super) const HOTKEY_WANTS: u64 = 0x98;
pub(super) static OUTSIDE: AtomicU64 = AtomicU64::new(0);
/// `uiScreenSecondaryScrollBehavior` (`SV_Brief` of the Log, the info
/// panels' `SV_Paragraph`/`SV_Text`/`SV_List`: what the right stick
/// scrolls): its vtable, its message handler (slot 21, `0x232d0d0`: the
/// message's `vt[1](msg, &type)` must give `AnalogMoveSecondary`
/// (`0x2a4f500` reads `[0x6969c58]`), then `0x232d1c0(&delta, dx at +0x10,
/// dy at +0x14, speed id [+0xa0])` and `0x232d230(widget, &delta)`).
pub(super) const SECONDARY_SCROLL_VTABLE: usize = 0x061b_ebd0;
pub(super) const SECONDARY_SCROLL_HANDLER: usize = 0x0232_d0d0;
/// The behaviour's bytes the handler reads (up to `+0xa4`).
pub(super) const SECONDARY_SCROLL_BYTES: u64 = 0xa8;
pub(super) static SECONDARY_SCROLL_OK: AtomicBool = AtomicBool::new(false);
/// The live hotkey, on, waiting for Accept, whose widget is the nearest
/// ancestor of `item` (itself included): what the dispatcher reaches with the
/// pad's A when the focused item has no selectable of its own.
///
/// # Safety
/// The UI's owner thread; checked reads.
pub(super) unsafe fn screen_accept_hotkey(base: usize, item: u64) -> Option<u64> {
    // SAFETY: every address here is `item` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let accept = type_id_at(ACCEPT_TYPE_ID);
        let mut ancestors = Vec::new();
        let mut at = item;
        for _ in 0..48 {
            if !is_widget(at) {
                break;
            }
            ancestors.push(at);
            // SAFETY: a checked read of a widget.
            at = rd::<u64>(at + WIDGET_PARENT);
        }
        HOT_LIVE
            .iter()
            .map(|c| c.load(Ordering::Acquire))
            .filter(|&h| h != 0 && is_behaviour(base, h, HOTKEY_VTABLE, HOTKEY_BYTES))
            // SAFETY: checked reads inside validated hotkeys (0xa8 bytes).
            .filter(|&h| rd::<u8>(h + HOTKEY_ON) == 1 && rd::<u32>(h + HOTKEY_WANTS) == accept)
            .filter_map(|h| nav_widget(h).and_then(|w| ancestors.iter().position(|&a| a == w)).map(|d| (d, h)))
            .min_by_key(|&(d, _)| d)
            .map(|(_, h)| h)
    }
}

/// The item's selectable for a click: its tab selectable if it has one, else
/// the `uiScreenSelectableBehavior` that waits for the pad A's message
/// (`+0x98` = Accept); without one, the first that does not wait for "reset
/// this option" (a row can carry `restoreDefaultsSingleHotkey`, a second
/// selectable: the first of the list is not always the one A drives).
///
/// # Safety
/// As [`behaviour_of`].
pub(super) unsafe fn selectable_of(base: usize, item: u64) -> (u64, &'static str) {
    // SAFETY: every address here is `item` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        // SAFETY: the caller's promise.
        {
            let tab = behaviour_of(base, item, TAB_TYPE_ID);
            if tab != 0 {
                return (tab, "tab");
            }
            let all = behaviours_of(base, item, SEL_TYPE_ID);
            let accept = type_id_at(ACCEPT_TYPE_ID);
            let reset = type_id_at(RESET_SINGLE_TYPE_ID);
            if let Some(&b) = all.iter().find(|&&b| accept != 0 && rd::<u32>(b + 0x98) == accept) {
                return (b, "selectable (Accept)");
            }
            match all.iter().find(|&&b| rd::<u32>(b + 0x98) != reset) {
                Some(&b) => (b, "selectable"),
                None => (0, "none"),
            }
        }
    }
}

/// As [`accept`] with the first flags given (`0x200` click, `8` accept / double click).
///
/// # Safety
/// As [`accept`].
pub(super) unsafe fn accept_with(base: usize, item: u64, flags: u32) -> (u64, &'static str, u32, u32) {
    // SAFETY: every address here is `item` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        type ActivateFn = unsafe extern "C" fn(u64, u32) -> u32;
        // SAFETY: the caller's promise.
        {
            let (sel, kind) = selectable_of(base, item);
            if sel == 0 {
                return (0, "none", 0, 0);
            }
            let activate = std::mem::transmute::<usize, ActivateFn>(base + ACTIVATE);
            let first = activate(sel, flags);
            let second = if first == 0 && flags != 8 { activate(sel, 8) } else { 0 };
            (sel, kind, first, second)
        }
    }
}

/// The message we hand to a behaviour's own handler (slot 21): an input
/// message of the type the handler waits for (its `vt[0](msg, &type)` says
/// yes only for `wanted`; every other question, such as "is this a cursor
/// message", gets no), with a direction byte at `+8` (what the adjustable's
/// handler reads). It walks the same path as the pad's message: the item's
/// own handler decides, sends its configured message and activates.
///
/// The analog messages (`AnalogMoveSecondary`, the right stick's scroll of
/// a panel) carry `{dx, dy}` at `+0x10`/`+0x14`, and their handler asks the
/// message's type through `vt[1](msg, &type)`: for them the vtable's slot 1
/// gives `wanted` ([`TYPED_MESSAGE_VTABLE`]).
#[repr(C)]
pub(super) struct UiMessage {
    pub(super) vtable: *const usize,
    pub(super) direction: i8,
    pub(super) _pad: [u8; 3],
    pub(super) wanted: u32,
    pub(super) dx: f32,
    pub(super) dy: f32,
    pub(super) _tail: [u8; 0x28],
}

const _: () = assert!(std::mem::offset_of!(UiMessage, direction) == 8);
const _: () = assert!(std::mem::offset_of!(UiMessage, wanted) == 0xc);
const _: () = assert!(std::mem::offset_of!(UiMessage, dx) == 0x10);
const _: () = assert!(std::mem::offset_of!(UiMessage, dy) == 0x14);

pub(super) unsafe extern "C" fn message_is(this: *const UiMessage, type_id: *const u32) -> u8 {
    // SAFETY: `this` is the message object we built for this call and `type_id` the title's
    // pointer argument.
    unsafe {
        // SAFETY: called by the title's handler with our message and a type id.
        u8::from(!type_id.is_null() && *type_id == (*this).wanted)
    }
}

pub(super) unsafe extern "C" fn message_id(_this: *const UiMessage, out: *mut i32) {
    // SAFETY: `out` is the title's out pointer for this call.
    unsafe {
        if !out.is_null() {
            // SAFETY: the handler's out parameter (an int: the id it logs).
            *out = 0;
        }
    }
}

pub(super) unsafe extern "C" fn message_type(this: *const UiMessage, out: *mut u32) {
    // SAFETY: `this` is the message object we built for this call and `out` the title's out
    // pointer.
    unsafe {
        if !out.is_null() {
            // SAFETY: the handler's out parameter (the message's type id).
            *out = (*this).wanted;
        }
    }
}

pub(super) unsafe extern "C" fn message_none() -> u64 {
    0
}

pub(super) static MESSAGE_VTABLE: LazyLock<[usize; 8]> = LazyLock::new(|| {
    let none = message_none as *const () as usize;
    [message_is as *const () as usize, message_id as *const () as usize, none, none, none, none, none, none]
});

pub(super) static TYPED_MESSAGE_VTABLE: LazyLock<[usize; 8]> = LazyLock::new(|| {
    let none = message_none as *const () as usize;
    [message_is as *const () as usize, message_type as *const () as usize, none, none, none, none, none, none]
});

/// Hands a message of type `wanted` (direction `dir`) to `behaviour`'s handler
/// (slot 21), if that handler is one we know. `None`: not handed.
///
/// # Safety
/// The UI's owner thread, a live behaviour, the handlers' bytes matched at install.
pub(super) unsafe fn hand_message(base: usize, behaviour: u64, wanted: u32, dir: i8) -> Option<u32> {
    // SAFETY: every address here is `behaviour` (the caller's promise) or read out of it through
    // the checked `rd`, on the UI's owner thread (the title's own call or its per-frame update),
    // and the title's functions at `base`, whose bytes matched at install.
    unsafe {
        // SAFETY: the caller's promise.
        hand_message_with(base, behaviour, wanted, dir, None)
    }
}

/// [`hand_message`], or with `analog = Some([dx, dy])` the right stick's
/// `AnalogMoveSecondary` to a `uiScreenSecondaryScrollBehavior` (its handler
/// `0x232d0d0`, accepted only for it and only once its bytes, its vtable's
/// slot 21 and the type id matched at install).
///
/// # Safety
/// As [`hand_message`].
pub(super) unsafe fn hand_message_with(base: usize, behaviour: u64, wanted: u32, dir: i8, analog: Option<[f32; 2]>) -> Option<u32> {
    // SAFETY: every address here is `behaviour` (the caller's promise) or read out of it through
    // the checked `rd`, on the UI's owner thread (the title's own call or its per-frame update),
    // and the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let s = SECTIONS.get()?;
        let bytes = if analog.is_some() { SECONDARY_SCROLL_BYTES } else { BEHAVIOUR_BYTES };
        if !heap_object(s, behaviour, bytes) {
            return None;
        }
        // SAFETY: the caller's promise; a behaviour starts with its vtable.
        {
            let vtable = rd::<u64>(behaviour);
            if !ptr_ok(vtable) {
                return None;
            }
            let handler = rd::<u64>(vtable + 21 * 8) as usize;
            let known = match analog {
                None => HANDLERS.iter().any(|&h| base + h == handler),
                Some(_) => {
                    SECONDARY_SCROLL_OK.load(Ordering::Relaxed)
                        && vtable == (base + SECONDARY_SCROLL_VTABLE) as u64
                        && handler == base + SECONDARY_SCROLL_HANDLER
                }
            };
            if !known {
                return None;
            }
            let [dx, dy] = analog.unwrap_or([0.0; 2]);
            let msg = UiMessage {
                vtable: if analog.is_some() { TYPED_MESSAGE_VTABLE.as_ptr() } else { MESSAGE_VTABLE.as_ptr() },
                direction: dir,
                _pad: [0; 3],
                wanted,
                dx,
                dy,
                _tail: [0; 0x28],
            };
            type HandleFn = unsafe extern "C" fn(u64, *const UiMessage) -> u32;
            Some(std::mem::transmute::<usize, HandleFn>(handler)(behaviour, &msg))
        }
    }
}

/// One step on an item's value (left/right) through its adjustable
/// behaviour's own handler. `None`: the item has none we can drive.
///
/// # Safety
/// The UI's owner thread, a live item, the calls' bytes matched at install.
pub(super) unsafe fn adjust(base: usize, item: u64, dir: i8) -> Option<(u64, u32)> {
    // SAFETY: every address here is `item` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        // SAFETY: the caller's promise.
        {
            let adj = behaviour_of(base, item, ADJ_TYPE_ID);
            if adj == 0 {
                return None;
            }
            type TypeFn = unsafe extern "C" fn(u32, u8, *mut u32);
            let mut wanted = 0u32;
            std::mem::transmute::<usize, TypeFn>(base + ADJ_MESSAGE_TYPE)(rd::<u32>(adj + 0x90), rd::<u8>(adj + 0x94), &mut wanted);
            hand_message(base, adj, wanted, dir).map(|r| (adj, r))
        }
    }
}

/// The real rects of an item's controls: its descendants (up to 4 deep),
/// visible, inside the row: the arrows = the two rightmost small ones in the
/// row's right third; the bar = the widest flat one between the middle and
/// the arrows.
///
/// # Safety
/// The UI's owner thread, a live item, the calls' bytes matched at install.
pub(super) unsafe fn controls_of(base: usize, item: &Item) -> (Option<[f32; 4]>, Option<[f32; 4]>, Option<[f32; 4]>) {
    // SAFETY: every address here is `item` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let row = item.rect;
        let mut rects: Vec<[f32; 4]> = Vec::new();
        let mut level = vec![item.widget];
        for _ in 0..4 {
            let mut next = Vec::new();
            for &w in &level {
                for c in child_widgets(w, 64) {
                    next.push(c);
                    if widget_visible(c) {
                        // SAFETY: the caller's promise; a widget (class test).
                        let r = widget_rect(base, c);
                        if rect_ok(&r) && r[0] >= row[0] - 1.0 && r[0] + r[2] <= row[0] + row[2] + 1.0 {
                            rects.push(r);
                        }
                    }
                }
            }
            level = next;
        }
        let right_third = row[0] + row[2] * (2.0 / 3.0);
        let mut small: Vec<[f32; 4]> = rects
            .iter()
            .copied()
            .filter(|r| r[0] >= right_third && r[2] <= 0.1 * row[2] && r[3] <= row[3])
            .collect();
        small.sort_by(|a, b| a[0].total_cmp(&b[0]));
        small.dedup_by(|a, b| (a[0] - b[0]).abs() < 1.0);
        let (left, right) = if small.len() >= 2 {
            (Some(small[small.len() - 2]), Some(small[small.len() - 1]))
        } else {
            (None, None)
        };
        let arrows_x = left.map_or(row[0] + row[2], |l| l[0]);
        let bar = rects
            .iter()
            .copied()
            .filter(|r| r[0] >= row[0] + 0.4 * row[2] && r[0] + r[2] <= arrows_x + 1.0 && r[3] < 0.5 * row[3] && r[2] > 0.1 * row[2])
            .max_by(|a, b| a[2].total_cmp(&b[2]));
        (left, right, bar)
    }
}


/// The key-mapping row (`crate::keymapscreen::row_of`, class and kind
/// checked there with checked reads) behind a list item: the item itself,
/// else a pointer held in its first 0x240 bytes (the row's data; the offset
/// found is logged). (row value, offset; `u64::MAX` = the item itself.)
///
/// # Safety
/// `widget` is title memory (its image, heaps or stacks) that no Rust value
/// owns or borrows, of an object alive for the call, on the UI thread, as
/// `crate::memcheck::read` requires; it is read only through the checked [`rd`].
pub(super) unsafe fn keymap_row_of(widget: u64) -> Option<(u32, u64)> {
    // SAFETY: every address here is `widget` (the caller's promise) or a
    // pointer read out of it through the checked `rd`, handed to `row_of`,
    // which checks its class and kind with checked reads; on the UI thread.
    unsafe {
        if let Some(row) = crate::keymapscreen::row_of(widget as usize) {
            return Some((row, u64::MAX));
        }
        (8..0x240u64).step_by(8).find_map(|off| {
            let p = rd::<u64>(widget + off);
            (p > 0x1_0000 && p >> 47 == 0 && p % 8 == 0)
                .then(|| crate::keymapscreen::row_of(p as usize))
                .flatten()
                .map(|row| (row, off))
        })
    }
}


/// `TXT_Value`'s name (the key-mapping row's keys on the right, prefab
/// `larp_keymap_valor`), as written and lowered.
pub(super) const TXT_VALUE_NAMES: [u32; 2] = [crate::keymaprow::hash_exact("TXT_Value"), crate::namehash::joaat("TXT_Value")];

/// The keys' text of a key-mapping row's item (its `TXT_Value` child, sized
/// to its text: icon 1 · icon 2): its rect.
///
/// # Safety
/// The owner thread (a look), the item live this look: title memory that
/// no Rust value owns or borrows, read only through the checked [`rd`].
pub(super) unsafe fn keymap_keys_rect(base: usize, item: u64) -> Option<[f32; 4]> {
    // SAFETY: `item` and its child widgets (the caller's promise), read
    // through the checked `rd`; their rects by the title's own function.
    unsafe {
        // `TXT_Value` is a child of the row's grid; the list item may wrap the
        // grid: up to 3 levels down, breadth first.
        let mut level = vec![item];
        for _ in 0..3 {
            let mut next = Vec::new();
            for w in level {
                for c in child_widgets(w, 32) {
                    let name = rd::<u32>(c + WIDGET_NAME);
                    if TXT_VALUE_NAMES.contains(&name) {
                        let r = widget_rect(base, c);
                        if rect_ok(&r) {
                            return Some(r);
                        }
                    }
                    next.push(c);
                }
            }
            level = next;
            if level.is_empty() {
                break;
            }
        }
        None
    }
}

/// Where a click lands on a key-mapping row with its keys on the right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum KeysHit {
    Key(usize),
    Name,
}

/// The measured place of the keys when `TXT_Value`'s rect is not found
/// (key 1 at ~0.86, key 2 at ~0.96 of the row's width).
const KEYS_FROM: f32 = 0.80;
const KEYS_SPLIT: f32 = 0.91;

/// Which key of a key-mapping row is at `x` (the row's keys as two items,
/// as the reference's two cells): the left half of the keys' text = key 1,
/// the right half = key 2; left of it = the name. Without the text's rect,
/// the measured shares of the row. Logged when `what` is given.
///
/// # Safety
/// As [`keymap_keys_rect`].
pub(super) unsafe fn keymap_hit(base: usize, item: &Item, x: f32, what: Option<&str>) -> KeysHit {
    // SAFETY: the caller's promise.
    let found = unsafe { keymap_keys_rect(base, item.widget) };
    // Only a rect in the row's right part counts (the keys are right-aligned).
    let rect = found.filter(|r| {
        r[0] >= item.rect[0] + item.rect[2] * 0.5 && r[0] + r[2] <= item.rect[0] + item.rect[2] + 8.0 && r[2] > 4.0
    });
    let fraction = if item.rect[2] > 0.0 { ((x - item.rect[0]) / item.rect[2]).clamp(0.0, 1.0) } else { 0.0 };
    let hit = match rect {
        Some(r) if x >= r[0] - 8.0 => KeysHit::Key(usize::from(x >= r[0] + r[2] * 0.5)),
        Some(_) => KeysHit::Name,
        None if fraction >= KEYS_SPLIT => KeysHit::Key(1),
        None if fraction >= KEYS_FROM => KeysHit::Key(0),
        None => KeysHit::Name,
    };
    let Some(what) = what else { return hit };
    tracing::info!(
        what,
        x,
        fraction,
        row_rect = ?item.rect,
        keys_rect = ?rect,
        keys_rect_found = ?found,
        hit = ?hit,
        "menu pointer: keyboard page: the keys' place in the row (TXT_Value's rect, else 0.80-0.91 key 1, 0.91-1 key 2)"
    );
    hit
}

/// [`keymap_hit`] as the key or `None` (on the name).
///
/// # Safety
/// As [`keymap_keys_rect`].
pub(super) unsafe fn keymap_slot_at(base: usize, item: &Item, x: f32, what: Option<&str>) -> Option<usize> {
    // SAFETY: the caller's promise.
    match unsafe { keymap_hit(base, item, x, what) } {
        KeysHit::Key(s) => Some(s),
        KeysHit::Name => None,
    }
}

/// A click on the keyboard page whose item holds no pointer to a row of
/// ours: the first few say what the item holds (heap pointers of its first
/// 0x240 bytes and their first word), to find where the row is.
///
/// # Safety
/// As [`keymap_row_of`].
pub(super) unsafe fn keymap_page_miss(widget: u64, what: &str) {
    static LINES: AtomicU32 = AtomicU32::new(0);
    if LINES.fetch_add(1, Ordering::Relaxed) >= 3 {
        return;
    }
    let base = BASE.load(Ordering::Relaxed) as u64;
    // SAFETY: `widget` (the caller's promise) and pointers read out of it,
    // read only through the checked `rd`.
    let held: Vec<String> = unsafe {
        (8..0x240u64)
            .step_by(8)
            .filter_map(|off| {
                let p = rd::<u64>(widget + off);
                if p <= 0x1_0000 || p >> 47 != 0 || p % 8 != 0 {
                    return None;
                }
                let first = rd::<u64>(p);
                let first = if base != 0 && first >= base && first < base + 0x0b00_0000 {
                    format!("image+{:#x}", first - base)
                } else {
                    format!("{first:#x}")
                };
                Some(format!("+{off:#x}={p:#x}({first})"))
            })
            .take(40)
            .collect()
    };
    tracing::info!(
        item = format_args!("{widget:#x}"),
        what,
        "menu pointer: keyboard page: no row of ours behind the item (keymapscreen::row_of on the item, the pointers in its first 0x240 bytes and the rows' interfaces); it holds {}",
        held.join(" ")
    );
}

pub(super) static RCLICK_PENDING: AtomicBool = AtomicBool::new(false);
pub(super) static RCLICK_POS_X: AtomicU32 = AtomicU32::new(0);
pub(super) static RCLICK_POS_Y: AtomicU32 = AtomicU32::new(0);
pub(super) static CLICK_PENDING: AtomicBool = AtomicBool::new(false);
/// The left button is down (a drag on a bar follows it).
pub(super) static BUTTON_HELD: AtomicBool = AtomicBool::new(false);
pub(super) static CLICK_POS_X: AtomicU32 = AtomicU32::new(0);
pub(super) static CLICK_POS_Y: AtomicU32 = AtomicU32::new(0);
pub(super) static ACCEPTED: AtomicU64 = AtomicU64::new(0);
pub(super) static VALUE_CHANGES: AtomicU64 = AtomicU64::new(0);
