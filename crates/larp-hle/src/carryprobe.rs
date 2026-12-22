//! Targeted call-stack, field-inspection, and experimental carry-split probe for
//! `0xF2BB78BB` (`ACTION_INTERACT`, build 1.0.2.1 RVAs from `0x140000000`).
//!
//! Ported from Tang (Tang000010)'s native-kbm `jogo/v1.3.1` commit e86901d
//! (GPL-3.0-or-later, as the rest of this crate).
//!
//! Two independent switches:
//! - `LARP_CARRY_TRACE=1`: read-only field & callstack trace (no mutations;
//!   `diagnostics` builds only).
//! - `LARP_CARRY_ON_R` (unset: on with the native key table): the split routing
//!   the hold "carry" prompt (`0xF2BB78BB` + carry world prompt) to `KEY_R` while
//!   leaving the tap "loot" and all other `0xF2BB78BB` interactions on `KEY_E`.
//!
//! The carry prompt is found by its label, in the title's language: Chinese
//! "扛起", English "Carry", Portuguese "Carregar", plus `LARP_CARRY_LABELS`
//! (comma-separated) for another language. The labels of the `0xF2BB78BB`
//! prompts seen are logged once each (`carry: ACTION_INTERACT prompt label`),
//! so a label not matched shows in the log.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

const PREFERRED: usize = 0x1_4000_0000;
const TARGET_HASH: u32 = 0xf2bb_78bb;
/// Temporary display-only hash written by `promptroute::action_token_hook` when building the
/// "扛起" / "Carry" world prompt, rewritten back to `TARGET_HASH` inside `0x1d87150`
/// (`token_icons_hook`) so only that exact prompt's hold `E` icon is swapped to `R`.
const CARRY_TOKEN_HASH: u32 = 0xf2bb_78ba;
const TARGET_KEY_ICON: u32 = 0x145;
const TARGET_RING_ICON: u32 = 0x445;
const REPLACE_KEY_ICON: u32 = 0x152;
const REPLACE_RING_ICON: u32 = 0x452;

const ACTION_RECORDS: usize = 0x0ab7_7bd8;
const CURRENT_USER: usize = 0x0ab7_a315;
const ACTION_RECORD_SIZE: usize = 0x160;
const ACTION_RECORD_HASH: usize = 0x128;
const RECORD_VALUES_OFF: usize = 0xd0;
const MOST_IDS: usize = 1024;

/// `0x36d9460(a1, option, a3) -> u32`: per-frame interaction option check.
const INTERACT_OPT_TEST: usize = 0x036d_9460;
const INTERACT_OPT_PROLOGUE: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55];
const INTERACT_OPT_CODE: [u8; 0x1c] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0x78,
    0x02, 0x00, 0x00, 0x4c, 0x89, 0xc7, 0x48, 0x89, 0xd6, 0x48, 0x89, 0xcb,
];

/// `0x36da310(a1, option, a3) -> u32`: interaction option action executor.
const INTERACT_OPT_EXEC: usize = 0x036d_a310;
const INTERACT_OPT_EXEC_PROLOGUE: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57];
const INTERACT_OPT_EXEC_CODE: [u8; 0x20] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0xa8, 0x01, 0x00, 0x00, 0xf6,
    0x82, 0xd8, 0x00, 0x00, 0x00, 0x02, 0x4c, 0x89, 0xc7, 0x48, 0x89, 0xd6, 0x48, 0x89, 0xcb, 0x0f,
];

/// `0x42d5d0(sub, active)`: prompt input sub-object updater (parent of `0x42d670`).
const PROMPT_SUB_UPDATE: usize = 0x0042_d5d0;
const PROMPT_SUB_UPDATE_PROLOGUE: [u8; 5] = [0x41, 0x56, 0x56, 0x57, 0x53];
const PROMPT_SUB_UPDATE_CODE: [u8; 0x10] = [
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x28, 0x48, 0x89, 0xce, 0x84, 0xd2, 0x74, 0x4b,
];

/// `0x42d780(sub, ctx, mode) -> u32`: prompt tap/hold arbitration reader.
const PROMPT_HOLD_CHECK: usize = 0x0042_d780;
const PROMPT_HOLD_CHECK_PROLOGUE: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55];
const PROMPT_HOLD_CHECK_CODE: [u8; 0x20] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x78,
    0xc5, 0xf8, 0x29, 0x7c, 0x24, 0x60, 0xc5, 0xf8, 0x29, 0x74, 0x24, 0x50, 0x48, 0x8b, 0x41, 0x08,
];

/// `0x6ac680(world, flag)`: world prompt hold progress & completion updater.
const WORLD_HOLD_PROGRESS: usize = 0x006a_c680;
const WORLD_HOLD_PROGRESS_PROLOGUE: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55];
const WORLD_HOLD_PROGRESS_CODE: [u8; 0x20] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x78,
    0xc5, 0x78, 0x29, 0x44, 0x24, 0x60, 0xc5, 0xf8, 0x29, 0x7c, 0x24, 0x50, 0xc5, 0xf8, 0x29, 0x74,
];

/// `0x503a40(a1, a2, option, a4, stack_flag)`: interaction target tick.
const INTERACT_TARGET: usize = 0x0050_3a40;
const INTERACT_TARGET_PROLOGUE: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55];
const INTERACT_TARGET_CODE: [u8; 0x20] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0xc8,
    0x00, 0x00, 0x00, 0x41, 0x8b, 0x80, 0x88, 0x00, 0x00, 0x00, 0x48, 0x89, 0xce, 0x4d, 0x89, 0xce,
];

/// `0x4db8640(values, entry, options) -> f32`: primary action float getter.
const VALUE_GET: usize = 0x04db_8640;
const VALUE_GET_PROLOGUE: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28];
const VALUE_GET_CODE: [u8; 0x20] = [
    0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x89, 0xcf, 0x44, 0x89, 0xc6, 0x41, 0x89, 0xd0, 0x8b,
    0x49, 0x04, 0x48, 0x8b, 0x57, 0x08, 0xe8, 0x25, 0x00, 0x00, 0x00, 0xc5, 0xfa, 0x10, 0x48, 0x04,
];

/// `0x501bd10(values, entry, options) -> f32`: secondary action float getter.
const OTHER_GET: usize = 0x0501_bd10;
const OTHER_GET_PROLOGUE: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28];
const OTHER_GET_CODE: [u8; 0x20] = [
    0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x89, 0xcf, 0x44, 0x89, 0xc6, 0x41, 0x89, 0xd0, 0x8b,
    0x49, 0x04, 0x48, 0x8b, 0x57, 0x08, 0xe8, 0x55, 0xc9, 0xd9, 0xff, 0xc5, 0xfa, 0x10, 0x48, 0x0c,
];

#[cfg(feature = "diagnostics")]
static TRACE_ON: LazyLock<bool> = LazyLock::new(|| larp_core::switch::on("LARP_CARRY_TRACE"));
static REMAP_ON: LazyLock<bool> = LazyLock::new(|| {
    larp_core::switch::tri("LARP_CARRY_ON_R").unwrap_or_else(crate::keymap::requested)
});
static INSTALLED: AtomicBool = AtomicBool::new(false);
static ICON_HOOKS_READY: AtomicBool = AtomicBool::new(false);
static VALUE_GET_VERIFIED_BASE: AtomicUsize = AtomicUsize::new(0);
static BASE: AtomicUsize = AtomicUsize::new(0);
static IMAGE_SIZE: AtomicUsize = AtomicUsize::new(0);

static TARGET_ID: AtomicU16 = AtomicU16::new(0);
static TARGET_VALUES: AtomicUsize = AtomicUsize::new(0);

static ORIGINAL_OPT_TEST: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_OPT_EXEC: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_SUB_UPDATE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_HOLD_CHECK: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_WORLD_HOLD: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_INTERACT_TARGET: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_VALUE_GET: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_OTHER_GET: AtomicUsize = AtomicUsize::new(0);

// Physical KEY_R tracking across mapper updates.
static R_PHYSICAL_DOWN: AtomicBool = AtomicBool::new(false);
static R_CUR_DOWN: AtomicBool = AtomicBool::new(false);
static R_PREV_DOWN: AtomicBool = AtomicBool::new(false);
static R_SUPPRESSED_DOWN: AtomicBool = AtomicBool::new(false);

// Carry prompt visibility & tracked world/sub pointers.
static CARRY_SEEN_US: AtomicU64 = AtomicU64::new(0);
const CARRY_WINDOW_US: u64 = 350_000;
static CARRY_WORLDS: LazyLock<Mutex<HashSet<usize>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static CARRY_SUBS: LazyLock<Mutex<HashMap<usize, usize>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

#[cfg(feature = "diagnostics")]
static LINES: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "diagnostics")]
const MAX_LINES: u64 = 1800;
#[cfg(feature = "diagnostics")]
static SEEN: LazyLock<Mutex<HashSet<u64>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static REMAP_LOG_LINES: AtomicU64 = AtomicU64::new(0);
const MAX_REMAP_LOG_LINES: u64 = 48;

thread_local! {
    static IN_CARRY_READ: Cell<u32> = const { Cell::new(0) };
    static CURRENT_WORLD: Cell<usize> = const { Cell::new(0) };
    static CARRY_DRAW_LIST: Cell<usize> = const { Cell::new(0) };
}

fn trace_enabled() -> bool {
    #[cfg(feature = "diagnostics")]
    {
        *TRACE_ON
    }
    #[cfg(not(feature = "diagnostics"))]
    {
        false
    }
}

pub fn active() -> bool {
    trace_enabled() && INSTALLED.load(Ordering::Acquire)
}

pub fn remap_active() -> bool {
    *REMAP_ON && INSTALLED.load(Ordering::Acquire)
}

pub fn any_on() -> bool {
    (trace_enabled() || *REMAP_ON) && INSTALLED.load(Ordering::Acquire)
}

fn now_us() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    u64::try_from(START.elapsed().as_micros()).unwrap_or(u64::MAX)
}

pub(crate) fn carry_prompt_recent() -> bool {
    let seen = CARRY_SEEN_US.load(Ordering::Acquire);
    seen != 0 && now_us().saturating_sub(seen) <= CARRY_WINDOW_US
}

/// Called from `nativekbm::tick_hook()` once per mapper update before gameplay readers.
pub(crate) fn tick() {
    if !any_on() {
        return;
    }
    let cur = R_CUR_DOWN.load(Ordering::Acquire);
    R_PREV_DOWN.store(cur, Ordering::Release);
    R_CUR_DOWN.store(R_PHYSICAL_DOWN.load(Ordering::Acquire), Ordering::Release);
}

/// Called from `nativekbm::kbm_listener` when `vk == 0x52` (`KEY_R`).
/// Returns `true` if the physical `KEY_R` event should be suppressed from the title's normal mapper
/// (so holding R to carry does not also trigger reload/shove), maintaining paired press/release parity.
pub(crate) fn on_r_key_event(pressed: bool) -> bool {
    R_PHYSICAL_DOWN.store(pressed, Ordering::Release);
    if !remap_active() {
        if !pressed && R_SUPPRESSED_DOWN.swap(false, Ordering::AcqRel) {
            return true;
        }
        return false;
    }
    if pressed {
        if carry_prompt_recent() {
            R_SUPPRESSED_DOWN.store(true, Ordering::Release);
            if REMAP_LOG_LINES.fetch_add(1, Ordering::Relaxed) < MAX_REMAP_LOG_LINES {
                tracing::info!(
                    frame = larp_gpu::frame::current(),
                    "carry remap: KEY_R press routed exclusively to carry prompt (normal KEY_R mapper actions suppressed while 扛起 is up)"
                );
            }
            return true;
        }
        false
    } else if R_SUPPRESSED_DOWN.swap(false, Ordering::AcqRel) {
        if REMAP_LOG_LINES.fetch_add(1, Ordering::Relaxed) < MAX_REMAP_LOG_LINES {
            tracing::info!(
                frame = larp_gpu::frame::current(),
                "carry remap: KEY_R release matched suppressed press"
            );
        }
        true
    } else {
        false
    }
}

/// Clears tracked `KEY_R` state when focus is lost so a held key cannot remain stuck pressed.
pub(crate) fn on_focus_lost() {
    R_PHYSICAL_DOWN.store(false, Ordering::Release);
    R_CUR_DOWN.store(false, Ordering::Release);
    R_PREV_DOWN.store(false, Ordering::Release);
    R_SUPPRESSED_DOWN.store(false, Ordering::Release);
}

/// Marks `0x1d87150` + `0x2a52d80` icon hooks active so `action_token_hook` can safely tag carry tokens.
pub(crate) fn mark_icon_hooks_ready() {
    ICON_HOOKS_READY.store(true, Ordering::Release);
}

/// Returns `true` if `carryprobe::install` already verified the stock `0x4db8640` prologue on `base`
/// before placing its detour, preventing install-order breakage if `mouselook`/`actionprobe` run later.
pub fn value_get_verified(base: usize) -> bool {
    base != 0 && VALUE_GET_VERIFIED_BASE.load(Ordering::Acquire) == base
}

/// Returns `CARRY_TOKEN_HASH` when building the display token for a "扛起"/"Carry" `0xF2BB78BB`
/// prompt so `0x1d87150` can tag only its resulting icon list for `override_hold_icon`.
pub(crate) fn rewrite_prompt_token(hash: u32, text: &str) -> Option<u32> {
    if !remap_active() || !ICON_HOOKS_READY.load(Ordering::Acquire) || hash != TARGET_HASH {
        return None;
    }
    let is_carry = if text.trim().is_empty() {
        IN_CARRY_READ.with(Cell::get) > 0
    } else {
        is_carry_label(text)
    };
    is_carry.then_some(CARRY_TOKEN_HASH)
}

fn rewrite_carry_token_bytes(bytes: &[u8]) -> Option<[u8; 65]> {
    if bytes.len() > 64 {
        return None;
    }
    let after_prefix = bytes.get(..8).filter(|p| p.eq_ignore_ascii_case(b"INPUTHC_")).map(|_| &bytes[8..])?;
    let hex = if after_prefix.len() >= 2 && after_prefix[..2].eq_ignore_ascii_case(b"0x") {
        &after_prefix[2..]
    } else {
        after_prefix
    };
    if !hex.eq_ignore_ascii_case(b"f2bb78ba") {
        return None;
    }
    let mut buf = [0u8; 65];
    buf[..bytes.len()].copy_from_slice(bytes);
    let last = bytes.len() - 1;
    buf[last] = if buf[last].is_ascii_uppercase() { b'B' } else { b'b' };
    Some(buf)
}

/// Wraps `0x1d87150` (`token_icons_hook`): clears any stale carry draw mark, rewrites a temporary
/// `INPUTHC_[0x]f2bb78ba` carry token back to `f2bb78bb` for native lookup, and marks `list` for
/// the immediately following `0x2a52d80` (`override_hold_icon`) call on this thread.
///
/// # Safety
/// `name` and `len` are the live token name slice passed to `0x1d87150` on this UI thread.
pub(crate) unsafe fn call_with_carry_token<R>(
    name: usize,
    len: usize,
    list: usize,
    call: impl FnOnce(usize, usize) -> R,
) -> R {
    CARRY_DRAW_LIST.with(|c| c.set(0));
    if remap_active() && name >= 0x1_0000 && list != 0 && (16..=64).contains(&len) {
        let mut raw = [0u8; 64];
        // SAFETY: guarded copy of the token's `len` ASCII bytes (`<= 64`).
        if unsafe { crate::memcheck::read_bytes(name, &mut raw[..len]) }
            && let Some(buf) = rewrite_carry_token_bytes(&raw[..len])
        {
            let ret = call(buf.as_ptr() as usize, len);
            CARRY_DRAW_LIST.with(|c| c.set(list));
            return ret;
        }
    }
    call(name, len)
}

pub(crate) fn clear_carry_draw_list() {
    CARRY_DRAW_LIST.with(|c| c.set(0));
}

/// Called from `keymapscreen::icon_draw_hook` (`0x2a52d80`) right after logging native icons.
/// When `LARP_CARRY_ON_R=1` and `list_ptr` matches the `list` just resolved for the "扛起" carry
/// prompt token in `0x1d87150`, rewrites the hold-framed `KEY_E` icon (`0x145` / `0x445`) to `KEY_R` (`0x152` / `0x452`).
pub(crate) fn override_hold_icon(list_ptr: usize, list_copy: &mut [u8], hold_arg5: u8) -> bool {
    let marked_list = CARRY_DRAW_LIST.with(|c| c.replace(0));
    if !remap_active() || hold_arg5 == 0 || list_ptr == 0 || marked_list != list_ptr || list_copy.len() < 0x30 {
        return false;
    }
    let count = u32::from_le_bytes(list_copy[0x18..0x1c].try_into().unwrap_or_default());
    let flags = list_copy[0x2c];
    if count != 1 || (flags & 1) == 0 {
        return false;
    }
    let icon0 = u32::from_le_bytes(list_copy[0..4].try_into().unwrap_or_default());
    let replacement = match icon0 {
        TARGET_KEY_ICON => REPLACE_KEY_ICON,
        TARGET_RING_ICON => REPLACE_RING_ICON,
        _ => return false,
    };
    list_copy[0..4].copy_from_slice(&replacement.to_le_bytes());
    if REMAP_LOG_LINES.fetch_add(1, Ordering::Relaxed) < MAX_REMAP_LOG_LINES {
        tracing::info!(
            from = format_args!("{icon0:#x}"),
            to = format_args!("{replacement:#x}"),
            list_flags = format_args!("{flags:#04x}"),
            hold_arg5,
            frame = larp_gpu::frame::current(),
            "carry remap: swapped hold prompt icon E -> R (扛起)"
        );
    }
    true
}

fn image_size(base: usize) -> usize {
    // SAFETY: `base` is the mapped title image whose headers stay live.
    unsafe {
        let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
        ((nt + 0x50) as *const u32).read_unaligned() as usize
    }
}

fn bytes_match(base: usize, rva: usize, expected: &[u8]) -> bool {
    if rva.saturating_add(expected.len()) > image_size(base) {
        return false;
    }
    // SAFETY: bounds verified against mapped image size.
    unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) == expected }
}

#[cfg(feature = "diagnostics")]
fn fnv_hash(items: &[u64]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &x in items {
        for b in x.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

#[cfg(feature = "diagnostics")]
fn seen_once(key: u64) -> bool {
    if !active() || LINES.load(Ordering::Relaxed) >= MAX_LINES {
        return false;
    }
    let mut set = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if set.len() >= 4096 {
        set.clear();
    }
    if set.insert(key) {
        LINES.fetch_add(1, Ordering::Relaxed);
        true
    } else {
        false
    }
}

#[cfg(feature = "diagnostics")]
fn title_stack(max_frames: usize) -> Vec<usize> {
    use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
    let base = BASE.load(Ordering::Acquire);
    let size = IMAGE_SIZE.load(Ordering::Acquire);
    if base == 0 || size == 0 {
        return Vec::new();
    }
    let mut raw = [std::ptr::null_mut(); 16];
    // SAFETY: writes at most 16 frame pointers into `raw`.
    let n = unsafe { RtlCaptureStackBackTrace(1, raw.len() as u32, raw.as_mut_ptr(), std::ptr::null_mut()) };
    raw[..usize::from(n)]
        .iter()
        .map(|&p| p as usize)
        .filter(|&a| a > base && a < base + size)
        .take(max_frames)
        .map(|a| PREFERRED + (a - base))
        .collect()
}

#[cfg(feature = "diagnostics")]
fn fmt_stack(stack: &[usize]) -> String {
    stack
        .iter()
        .map(|a| format!("{a:#x}"))
        .collect::<Vec<_>>()
        .join(",")
}

fn resolve_target_values() -> usize {
    let cached = TARGET_VALUES.load(Ordering::Relaxed);
    if cached != 0 {
        return cached;
    }
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return 0;
    }
    // SAFETY: `ACTION_RECORDS` is inside the mapped title image.
    let records = unsafe { ((base + ACTION_RECORDS) as *const usize).read_volatile() };
    if records < 0x1_0000 {
        return 0;
    }
    for id in 1..MOST_IDS {
        let rec = records + id * ACTION_RECORD_SIZE;
        // SAFETY: guarded read via `memcheck::read` before accepting the record.
        let hash = unsafe { crate::memcheck::read::<u32>(rec + ACTION_RECORD_HASH) };
        if hash == Some(TARGET_HASH) {
            TARGET_ID.store(id as u16, Ordering::Release);
            let values = rec + RECORD_VALUES_OFF;
            TARGET_VALUES.store(values, Ordering::Release);
            if active() {
                tracing::info!(
                    id,
                    record = format_args!("{rec:#x}"),
                    values = format_args!("{values:#x}"),
                    "carry probe: resolved target action 0xF2BB78BB record and +0xd0 values pointer"
                );
            }
            return values;
        }
    }
    0
}

fn record_hash(id: u16, user: u8) -> Option<u32> {
    if id == 0 || user == 0 {
        return None;
    }
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return None;
    }
    // SAFETY: image globals verified at install.
    let (records, current_user) = unsafe {
        (
            ((base + ACTION_RECORDS) as *const usize).read_volatile(),
            ((base + CURRENT_USER) as *const u8).read_volatile(),
        )
    };
    if user != current_user || records < 0x1_0000 {
        return None;
    }
    let rec = records + usize::from(id) * ACTION_RECORD_SIZE;
    // SAFETY: checked read of action record hash.
    let hash = unsafe { crate::memcheck::read::<u32>(rec + ACTION_RECORD_HASH) }?;
    if hash == TARGET_HASH {
        TARGET_ID.store(id, Ordering::Release);
        TARGET_VALUES.store(rec + RECORD_VALUES_OFF, Ordering::Release);
    }
    Some(hash)
}

unsafe fn read_title_string(base_ptr: usize, off: usize) -> String {
    if base_ptr < 0x1_0000 {
        return String::new();
    }
    // SAFETY: guarded reads through `crate::memcheck` matching the title's 16-byte string layout.
    let Some(raw) = (unsafe { crate::memcheck::read::<[u8; 16]>(base_ptr + off) }) else {
        return String::new();
    };
    let inline = (raw[15] as i8) < 0;
    let mut buf = [0u8; 96];
    let limit = if inline {
        buf[..15].copy_from_slice(&raw[..15]);
        15
    } else {
        let ptr = usize::from_le_bytes(raw[..8].try_into().unwrap_or_default());
        if ptr < 0x1_0000 || !unsafe { crate::memcheck::read_bytes(ptr, &mut buf) } {
            return String::new();
        }
        96
    };
    let bytes: Vec<u8> = buf[..limit].iter().copied().take_while(|&b| b != 0).collect();
    String::from_utf8_lossy(&bytes).chars().filter(|c| !c.is_control()).collect()
}

/// The carry prompt's label in the Latin-script languages known (lower case).
const CARRY_LABELS: [&str; 2] = ["carry", "carregar"];

/// `LARP_CARRY_LABELS`: more labels, comma-separated (lower-cased).
static EXTRA_LABELS: LazyLock<Vec<String>> = LazyLock::new(|| {
    std::env::var("LARP_CARRY_LABELS")
        .map(|v| v.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default()
});

/// `text` is `label`, or starts with it and a space.
fn label_is(text: &str, label: &str) -> bool {
    text == label || text.strip_prefix(label).is_some_and(|rest| rest.starts_with(char::is_whitespace))
}

fn is_carry_label(text: &str) -> bool {
    let t = text.trim().to_lowercase();
    if t.is_empty() {
        return false;
    }
    t.contains("扛起")
        || CARRY_LABELS.iter().any(|l| label_is(&t, l))
        || EXTRA_LABELS.iter().any(|l| label_is(&t, l))
}

/// The labels of the `0xF2BB78BB` prompts already logged (release builds too:
/// the one way to see a language's carry label).
static LABELS_LOGGED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
const MAX_LABELS_LOGGED: usize = 32;

/// Logs `text`, the label of a `0xF2BB78BB` prompt, once.
fn log_label(source: &'static str, text: &str, carry: bool, hold_dur: u32) {
    let t = text.trim();
    if t.is_empty() {
        return;
    }
    let mut set = LABELS_LOGGED.lock().unwrap_or_else(|e| e.into_inner());
    if set.len() >= MAX_LABELS_LOGGED || !set.insert(t.to_owned()) {
        return;
    }
    drop(set);
    tracing::info!(
        label = %t,
        carry,
        hold_dur,
        source,
        "carry: ACTION_INTERACT prompt label (carry = R on hold; a carry label not matched: LARP_CARRY_LABELS)"
    );
}

unsafe fn resolve_world_sub(world: usize) -> usize {
    if world < 0x1_0000 {
        return 0;
    }
    // SAFETY: `fn_4fbd2b0` reads `world + 0xc40` else `world + 0xc08`.
    let heap = unsafe { crate::memcheck::read::<usize>(world + 0xc40) }.unwrap_or(0);
    if heap >= 0x1_0000 { heap } else { world + 0xc08 }
}

unsafe fn pair_array_has_target(arr_addr: usize, count: usize) -> Option<(u16, u8)> {
    let n = count.min(8);
    for i in 0..n {
        // SAFETY: guarded read of `{u16 id, u8 user, u8}`.
        let Some(b) = (unsafe { crate::memcheck::read::<[u8; 3]>(arr_addr + i * 4) }) else {
            continue;
        };
        let id = u16::from_le_bytes([b[0], b[1]]);
        let user = b[2];
        if record_hash(id, user) == Some(TARGET_HASH) {
            return Some((id, user));
        }
    }
    None
}

unsafe fn update_carry_world(world: usize) -> Option<(bool, String, usize, u32)> {
    if world < 0x1_0000 {
        return None;
    }
    // SAFETY: guarded reads of world prompt text and sub-object (`+0xb50`, `+0xc08`/`+0xc40`).
    let text = unsafe { read_title_string(world, 0xb50) };
    let sub = unsafe { resolve_world_sub(world) };
    let hold_dur = if sub >= 0x1_0000 {
        unsafe { crate::memcheck::read::<u32>(sub + 0x2c) }.unwrap_or(0)
    } else {
        0
    };
    let carry = is_carry_label(&text);
    let mut worlds = CARRY_WORLDS.lock().unwrap_or_else(|e| e.into_inner());
    let mut subs = CARRY_SUBS.lock().unwrap_or_else(|e| e.into_inner());
    if carry {
        if worlds.len() >= 1024 {
            worlds.clear();
        }
        if subs.len() >= 1024 {
            subs.clear();
        }
        worlds.insert(world);
        if sub >= 0x1_0000 {
            subs.insert(sub, world);
        }
        CARRY_SEEN_US.store(now_us(), Ordering::Release);
    } else if !text.is_empty() {
        worlds.remove(&world);
        if sub >= 0x1_0000 {
            subs.remove(&sub);
        }
    }
    let known = carry || worlds.contains(&world);
    Some((known, text, sub, hold_dur))
}

struct CarryGuard {
    entered_carry: bool,
    prev_world: usize,
}

impl Drop for CarryGuard {
    fn drop(&mut self) {
        if self.entered_carry {
            IN_CARRY_READ.with(|c| c.set(c.get().saturating_sub(1)));
        }
        CURRENT_WORLD.with(|w| w.set(self.prev_world));
    }
}

fn enter_scope(carry: bool, world: usize) -> CarryGuard {
    let prev_world = if world != 0 {
        CURRENT_WORLD.with(|w| w.replace(world))
    } else {
        CURRENT_WORLD.with(Cell::get)
    };
    if carry {
        IN_CARRY_READ.with(|c| c.set(c.get().saturating_add(1)));
    }
    CarryGuard { entered_carry: carry, prev_world }
}

type OptTestFn = unsafe extern "C" fn(usize, usize, usize) -> u32;
type OptExecFn = unsafe extern "C" fn(usize, usize, usize) -> u32;
type SubUpdateFn = unsafe extern "C" fn(usize, u8);
type HoldCheckFn = unsafe extern "C" fn(usize, usize, u32) -> u32;
type WorldHoldFn = unsafe extern "C" fn(usize, u8);
type InteractTargetFn = unsafe extern "C" fn(usize, usize, usize, usize, u8);
type ValueGetFn = unsafe extern "C" fn(usize, u32, u32) -> f32;

unsafe fn inspect_option(option: usize) -> (bool, usize, String, bool, (u16, u8)) {
    if !any_on() || option < 0x1_0000 {
        return (false, 0, String::new(), false, (0, 0));
    }
    // SAFETY: guarded reads of `option + 0x2e8` and `option + 0x1f0`.
    let Some(b) = (unsafe { crate::memcheck::read::<[u8; 3]>(option + 0x2e8) }) else {
        return (false, 0, String::new(), false, (0, 0));
    };
    let id = u16::from_le_bytes([b[0], b[1]]);
    let user = b[2];
    if record_hash(id, user) != Some(TARGET_HASH) {
        return (false, 0, String::new(), false, (id, user));
    }
    let world = unsafe { crate::memcheck::read::<usize>(option + 0x1f0) }.unwrap_or(0);
    let (is_carry, world_text) = if let Some((c, t, _, _)) = unsafe { update_carry_world(world) } {
        (c, t)
    } else {
        (false, String::new())
    };
    (true, world, world_text, is_carry, (id, user))
}

unsafe extern "C" fn opt_test_hook(a1: usize, option: usize, a3: usize) -> u32 {
    let (is_target, world, world_text, is_carry, id_user) = unsafe { inspect_option(option) };
    #[cfg(not(feature = "diagnostics"))]
    let _ = (&world_text, &id_user, is_target);
    let _guard = enter_scope(is_carry, world);
    let original = ORIGINAL_OPT_TEST.load(Ordering::Acquire);
    // SAFETY: original prologue saved before hook activation; args forwarded unchanged.
    let ret = unsafe { std::mem::transmute::<usize, OptTestFn>(original)(a1, option, a3) };
    #[cfg(feature = "diagnostics")]
    if active() && is_target {
        // SAFETY: checked reads of candidate fields on `option`.
        let (w08, w0c, dc, e0, f0) = unsafe {
            (
                crate::memcheck::read::<u32>(option + 0x08).unwrap_or(0),
                crate::memcheck::read::<u32>(option + 0x0c).unwrap_or(0),
                crate::memcheck::read::<u32>(option + 0xdc).unwrap_or(0),
                crate::memcheck::read::<u32>(option + 0xe0).unwrap_or(0),
                crate::memcheck::read::<u32>(option + 0xf0).unwrap_or(0),
            )
        };
        let stack = title_stack(8);
        let top = stack.first().copied().unwrap_or(0) as u64;
        let second = stack.get(1).copied().unwrap_or(0) as u64;
        let key = fnv_hash(&[1, option as u64, u64::from(ret), u64::from(dc), u64::from(e0), world as u64, top, second]);
        if seen_once(key) {
            tracing::info!(
                option = format_args!("{option:#x}"),
                world = format_args!("{world:#x}"),
                world_text = %world_text,
                carry = is_carry,
                id = id_user.0,
                user = id_user.1,
                ret = format_args!("{ret:#x}"),
                w08 = format_args!("{w08:#x}"),
                w0c = format_args!("{w0c:#x}"),
                dc = format_args!("{dc:#x}"),
                e0 = format_args!("{e0:#x}"),
                f0 = format_args!("{f0:#x}"),
                callers = %fmt_stack(&stack),
                frame = larp_gpu::frame::current(),
                "carry probe: 0x36d9460 option test on 0xF2BB78BB"
            );
        }
    }
    ret
}

unsafe extern "C" fn opt_exec_hook(a1: usize, option: usize, a3: usize) -> u32 {
    let (is_target, world, world_text, is_carry, id_user) = unsafe { inspect_option(option) };
    #[cfg(not(feature = "diagnostics"))]
    let _ = (&world_text, &id_user, is_target);
    let _guard = enter_scope(is_carry, world);
    let original = ORIGINAL_OPT_EXEC.load(Ordering::Acquire);
    // SAFETY: original prologue saved before hook activation; args forwarded unchanged.
    let ret = unsafe { std::mem::transmute::<usize, OptExecFn>(original)(a1, option, a3) };
    #[cfg(feature = "diagnostics")]
    if active() && is_target {
        let stack = title_stack(8);
        let top = stack.first().copied().unwrap_or(0) as u64;
        let key = fnv_hash(&[11, option as u64, u64::from(ret), world as u64, top]);
        if seen_once(key) {
            tracing::info!(
                option = format_args!("{option:#x}"),
                world = format_args!("{world:#x}"),
                world_text = %world_text,
                carry = is_carry,
                id = id_user.0,
                user = id_user.1,
                ret = format_args!("{ret:#x}"),
                callers = %fmt_stack(&stack),
                frame = larp_gpu::frame::current(),
                "carry probe: 0x36da310 option exec on 0xF2BB78BB"
            );
        }
    }
    ret
}

unsafe fn inspect_sub(sub: usize) -> (bool, usize, u32, u32, i32, Option<(u16, u8)>, bool, usize, String) {
    if sub < 0x1_0000 {
        return (false, 0, 0, 0, 0, None, false, 0, String::new());
    }
    // SAFETY: `fn_42d5d0` & `fn_42d780` read `sub + 8` (`r15`), `sub + 0x24`, `sub + 0x2c`.
    let (r15, start_ts, hold_dur) = unsafe {
        (
            crate::memcheck::read::<usize>(sub + 0x08).unwrap_or(0),
            crate::memcheck::read::<u32>(sub + 0x24).unwrap_or(0),
            crate::memcheck::read::<u32>(sub + 0x2c).unwrap_or(0),
        )
    };
    let (pair_count, target_pair) = if r15 >= 0x1_0000 {
        let cnt = unsafe { crate::memcheck::read::<i32>(r15 + 0x10) }.unwrap_or(0);
        let found = if cnt > 0 {
            unsafe { pair_array_has_target(r15, cnt as usize) }
        } else {
            None
        };
        (cnt, found)
    } else {
        (0, None)
    };
    let cur_world = CURRENT_WORLD.with(Cell::get);
    let mut world_text = String::new();
    let mapped_world = CARRY_SUBS.lock().unwrap_or_else(|e| e.into_inner()).get(&sub).copied();
    let mut is_carry = mapped_world.is_some();
    let resolved_world = if cur_world >= 0x1_0000 { cur_world } else { mapped_world.unwrap_or(0) };
    if resolved_world >= 0x1_0000 {
        if let Some((c, t, _, _)) = unsafe { update_carry_world(resolved_world) } {
            is_carry |= c;
            world_text = t;
        }
    } else if target_pair.is_some() {
        // Embedded `world + 0xc08` case only: verify `world + 0xc40 == 0` before reading text.
        let candidate = sub.saturating_sub(0xc08);
        if candidate >= 0x1_0000 {
            let heap = unsafe { crate::memcheck::read::<usize>(candidate + 0xc40) }.unwrap_or(1);
            if heap == 0 {
                if let Some((c, t, _, _)) = unsafe { update_carry_world(candidate) } {
                    is_carry |= c;
                    world_text = t;
                }
            }
        }
    }
    (target_pair.is_some(), r15, start_ts, hold_dur, pair_count, target_pair, is_carry, resolved_world, world_text)
}

unsafe extern "C" fn sub_update_hook(sub: usize, active_flag: u8) {
    let (is_target, _r15, start_ts, hold_dur, pair_count, pair, is_carry, resolved_world, world_text) = if any_on() {
        unsafe { inspect_sub(sub) }
    } else {
        (false, 0, 0, 0, 0, None, false, 0, String::new())
    };
    #[cfg(not(feature = "diagnostics"))]
    let _ = (active_flag, start_ts, hold_dur, pair_count, pair, &world_text);
    let _guard = enter_scope(is_carry && is_target, resolved_world);
    #[cfg(feature = "diagnostics")]
    if active() && is_target {
        let stack = title_stack(8);
        let s0 = stack.first().copied().unwrap_or(0) as u64;
        let key = fnv_hash(&[12, sub as u64, u64::from(active_flag), u64::from(hold_dur), u64::from(is_carry), s0]);
        if seen_once(key) {
            let (id, user) = pair.unwrap_or((0, 0));
            tracing::info!(
                sub = format_args!("{sub:#x}"),
                active_flag,
                hold_dur,
                start_ts,
                pair_count,
                id,
                user,
                carry = is_carry,
                world_text = %world_text,
                callers = %fmt_stack(&stack),
                frame = larp_gpu::frame::current(),
                "carry probe: 0x42d5d0 sub update on 0xF2BB78BB"
            );
        }
    }
    let original = ORIGINAL_SUB_UPDATE.load(Ordering::Acquire);
    // SAFETY: original prologue saved before hook activation; args forwarded unchanged.
    unsafe { std::mem::transmute::<usize, SubUpdateFn>(original)(sub, active_flag) };
}

unsafe extern "C" fn hold_check_hook(sub: usize, ctx: usize, mode: u32) -> u32 {
    let (is_target, r15, start_ts, hold_dur, pair_count, pair, is_carry, resolved_world, world_text) = if any_on() {
        unsafe { inspect_sub(sub) }
    } else {
        (false, 0, 0, 0, 0, None, false, 0, String::new())
    };
    #[cfg(not(feature = "diagnostics"))]
    let _ = (r15, start_ts, hold_dur, pair_count, pair, &world_text);
    let _guard = enter_scope(is_carry && is_target, resolved_world);
    let original = ORIGINAL_HOLD_CHECK.load(Ordering::Acquire);
    // SAFETY: original prologue saved before hook activation; args forwarded unchanged.
    let ret = unsafe { std::mem::transmute::<usize, HoldCheckFn>(original)(sub, ctx, mode) };
    #[cfg(feature = "diagnostics")]
    if active() && is_target {
        let stack = title_stack(8);
        let s0 = stack.first().copied().unwrap_or(0) as u64;
        let nonzero_ret = u64::from(ret != 0);
        let key = fnv_hash(&[13, sub as u64, u64::from(mode), u64::from(hold_dur), nonzero_ret, u64::from(is_carry), s0]);
        if seen_once(key) {
            let (id, user) = pair.unwrap_or((0, 0));
            tracing::info!(
                sub = format_args!("{sub:#x}"),
                r15 = format_args!("{r15:#x}"),
                mode,
                ret,
                hold_dur,
                start_ts,
                pair_count,
                id,
                user,
                carry = is_carry,
                world_text = %world_text,
                callers = %fmt_stack(&stack),
                frame = larp_gpu::frame::current(),
                "carry probe: 0x42d780 prompt hold/tap check on 0xF2BB78BB"
            );
        }
    }
    ret
}

unsafe extern "C" fn world_hold_hook(world: usize, flag: u8) {
    let mut is_target = false;
    let mut is_carry = false;
    let mut world_text = String::new();
    let mut sub = 0usize;
    let mut hold_dur = 0u32;
    let mut pair_count = 0i32;
    let mut id_user = (0u16, 0u8);
    let mut c64 = 0.0f32;
    let mut c70 = 0.0f32;
    let mut c7d = 0u8;

    if any_on() && world >= 0x1_0000 {
        // SAFETY: `fn_6ac680` reads `world + 0x40` count and `world + 0x30` pairs.
        pair_count = unsafe { crate::memcheck::read::<i32>(world + 0x40) }.unwrap_or(0);
        if pair_count > 0 {
            if let Some(p) = unsafe { pair_array_has_target(world + 0x30, pair_count as usize) } {
                is_target = true;
                id_user = p;
                if let Some((c, t, s, hd)) = unsafe { update_carry_world(world) } {
                    is_carry = c;
                    world_text = t;
                    sub = s;
                    hold_dur = hd;
                }
                c64 = unsafe { crate::memcheck::read::<f32>(world + 0xc64) }.unwrap_or(0.0);
                c70 = unsafe { crate::memcheck::read::<f32>(world + 0xc70) }.unwrap_or(0.0);
                c7d = unsafe { crate::memcheck::read::<u8>(world + 0xc7d) }.unwrap_or(0);
            }
        }
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = (is_target, &world_text, sub, hold_dur, pair_count, id_user, c64, c70, c7d);
    let _guard = enter_scope(is_carry, world);
    #[cfg(feature = "diagnostics")]
    if active() && is_target {
        let stack = title_stack(8);
        let s0 = stack.first().copied().unwrap_or(0) as u64;
        let key = fnv_hash(&[14, world as u64, u64::from(flag), u64::from(hold_dur), u64::from(c7d), u64::from(is_carry), s0]);
        if seen_once(key) {
            tracing::info!(
                world = format_args!("{world:#x}"),
                sub = format_args!("{sub:#x}"),
                flag,
                hold_dur,
                c64,
                c70,
                c7d = format_args!("{c7d:#04x}"),
                pair_count,
                id = id_user.0,
                user = id_user.1,
                carry = is_carry,
                text = %world_text,
                callers = %fmt_stack(&stack),
                frame = larp_gpu::frame::current(),
                "carry probe: 0x6ac680 world hold progress on 0xF2BB78BB"
            );
        }
    }
    let original = ORIGINAL_WORLD_HOLD.load(Ordering::Acquire);
    // SAFETY: original prologue saved before hook activation; args forwarded unchanged.
    unsafe { std::mem::transmute::<usize, WorldHoldFn>(original)(world, flag) };
}

unsafe extern "C" fn interact_target_hook(a1: usize, a2: usize, option: usize, a4: usize, stack_flag: u8) {
    let (is_target, world, world_text, is_carry, id_user) = unsafe { inspect_option(option) };
    #[cfg(not(feature = "diagnostics"))]
    let _ = (is_target, &world_text, id_user);
    let _guard = enter_scope(is_carry, world);
    #[cfg(feature = "diagnostics")]
    if active() && is_target {
        let stack = title_stack(8);
        let s0 = stack.first().copied().unwrap_or(0) as u64;
        let key = fnv_hash(&[15, option as u64, world as u64, u64::from(stack_flag), u64::from(is_carry), s0]);
        if seen_once(key) {
            tracing::info!(
                option = format_args!("{option:#x}"),
                world = format_args!("{world:#x}"),
                world_text = %world_text,
                carry = is_carry,
                id = id_user.0,
                user = id_user.1,
                stack_flag,
                callers = %fmt_stack(&stack),
                frame = larp_gpu::frame::current(),
                "carry probe: 0x503a40 interact target tick on 0xF2BB78BB"
            );
        }
    }
    let original = ORIGINAL_INTERACT_TARGET.load(Ordering::Acquire);
    // SAFETY: original prologue saved before hook activation; args forwarded unchanged.
    unsafe { std::mem::transmute::<usize, InteractTargetFn>(original)(a1, a2, option, a4, stack_flag) };
}

#[cfg(feature = "diagnostics")]
unsafe fn log_value_read(
    kind: &'static str,
    tag: u64,
    values: usize,
    entry: u32,
    options: u32,
    val: f32,
    overridden: bool,
) {
    let target = resolve_target_values();
    if target == 0 || values != target {
        return;
    }
    let stack = title_stack(10);
    let nonzero = u64::from(val.abs() > 0.001);
    let cur_world = CURRENT_WORLD.with(Cell::get);
    let in_carry = IN_CARRY_READ.with(Cell::get) > 0;
    let s0 = stack.first().copied().unwrap_or(0) as u64;
    let s1 = stack.get(1).copied().unwrap_or(0) as u64;
    let s2 = stack.get(2).copied().unwrap_or(0) as u64;
    let s3 = stack.get(3).copied().unwrap_or(0) as u64;
    let key = fnv_hash(&[
        tag,
        nonzero,
        u64::from(entry),
        u64::from(options),
        u64::from(in_carry),
        u64::from(overridden),
        s0,
        s1,
        s2,
        s3,
    ]);
    if seen_once(key) {
        let world_text = if cur_world >= 0x1_0000 {
            // SAFETY: `cur_world` is alive for the active prompt frame.
            unsafe { read_title_string(cur_world, 0xb50) }
        } else {
            String::new()
        };
        tracing::info!(
            kind,
            id = TARGET_ID.load(Ordering::Relaxed),
            entry,
            options = format_args!("{options:#x}"),
            val,
            nonzero = nonzero != 0,
            carry_scope = in_carry,
            overridden_by_r = overridden,
            world = format_args!("{cur_world:#x}"),
            world_text = %world_text,
            callers = %fmt_stack(&stack),
            frame = larp_gpu::frame::current(),
            "carry probe: value reader on 0xF2BB78BB"
        );
    }
}

unsafe extern "C" fn value_get_hook(values: usize, entry: u32, options: u32) -> f32 {
    let original = ORIGINAL_VALUE_GET.load(Ordering::Acquire);
    // SAFETY: original prologue saved before hook activation; args forwarded unchanged.
    let mut val = unsafe { std::mem::transmute::<usize, ValueGetFn>(original)(values, entry, options) };
    let mut overridden = false;
    if any_on() && values >= 0x1_0000 {
        if remap_active() && IN_CARRY_READ.with(Cell::get) > 0 && values == resolve_target_values() {
            val = if R_CUR_DOWN.load(Ordering::Acquire) { 1.0 } else { 0.0 };
            overridden = true;
        }
        #[cfg(feature = "diagnostics")]
        if active() {
            // SAFETY: only compares `values` against cached target pointer and captures stack.
            unsafe { log_value_read("0x4db8640 (+4 value)", 2, values, entry, options, val, overridden) };
        }
    }
    let _ = overridden;
    val
}

unsafe extern "C" fn other_get_hook(values: usize, entry: u32, options: u32) -> f32 {
    let original = ORIGINAL_OTHER_GET.load(Ordering::Acquire);
    // SAFETY: original prologue saved before hook activation; args forwarded unchanged.
    let mut val = unsafe { std::mem::transmute::<usize, ValueGetFn>(original)(values, entry, options) };
    let mut overridden = false;
    if any_on() && values >= 0x1_0000 {
        if remap_active() && IN_CARRY_READ.with(Cell::get) > 0 && values == resolve_target_values() {
            val = if R_PREV_DOWN.load(Ordering::Acquire) { 1.0 } else { 0.0 };
            overridden = true;
        }
        #[cfg(feature = "diagnostics")]
        if active() {
            // SAFETY: only compares `values` against cached target pointer and captures stack.
            unsafe { log_value_read("0x501bd10 (+0xc other)", 3, values, entry, options, val, overridden) };
        }
    }
    let _ = overridden;
    val
}

pub(crate) fn enter_world_prompt(world: usize, _prompt: usize) -> (bool, usize) {
    let prev_world = CURRENT_WORLD.with(Cell::get);
    if !any_on() || world < 0x1_0000 {
        return (false, prev_world);
    }
    // SAFETY: `world` is the live world prompt passed to `0x47e480`.
    let pair_count = unsafe { crate::memcheck::read::<i32>(world + 0x40) }.unwrap_or(0);
    let has_target = pair_count > 0 && unsafe { pair_array_has_target(world + 0x30, pair_count as usize) }.is_some();
    if let Some((is_carry, text, sub, hold_dur)) = unsafe { update_carry_world(world) } {
        if has_target {
            log_label("world prompt", &text, is_carry, hold_dur);
        }
        CURRENT_WORLD.with(|w| w.set(world));
        if is_carry {
            IN_CARRY_READ.with(|c| c.set(c.get().saturating_add(1)));
        }
        #[cfg(not(feature = "diagnostics"))]
        let _ = (has_target, &text, sub, hold_dur);
        #[cfg(feature = "diagnostics")]
        if active() && has_target {
            // SAFETY: guarded field reads on `world`.
            let (c70, c7d) = unsafe {
                (
                    crate::memcheck::read::<f32>(world + 0xc70).unwrap_or(0.0),
                    crate::memcheck::read::<u8>(world + 0xc7d).unwrap_or(0),
                )
            };
            let stack = title_stack(8);
            let s0 = stack.first().copied().unwrap_or(0) as u64;
            let key = fnv_hash(&[16, world as u64, u64::from(hold_dur), u64::from(c7d), u64::from(is_carry), s0]);
            if seen_once(key) {
                tracing::info!(
                    world = format_args!("{world:#x}"),
                    sub = format_args!("{sub:#x}"),
                    hold_dur,
                    c70,
                    c7d = format_args!("{c7d:#04x}"),
                    pair_count,
                    carry = is_carry,
                    world_text = %text,
                    callers = %fmt_stack(&stack),
                    frame = larp_gpu::frame::current(),
                    "carry probe: 0x47e480 world prompt enter on 0xF2BB78BB"
                );
            }
        }
        return (is_carry, prev_world);
    }
    (false, prev_world)
}

pub(crate) fn exit_world_prompt((entered_carry, prev_world): (bool, usize)) {
    if !any_on() {
        return;
    }
    if entered_carry {
        IN_CARRY_READ.with(|c| c.set(c.get().saturating_sub(1)));
    }
    CURRENT_WORLD.with(|w| w.set(prev_world));
}

#[cfg(feature = "diagnostics")]
#[allow(dead_code)] // Tang's `prompticons::first_binding_from` call: that hook differs here.
pub(crate) fn note_first_binding(caller_rva: usize, id: u16, user: u8, gameplay_reader: bool) {
    if !active() || record_hash(id, user) != Some(TARGET_HASH) {
        return;
    }
    let stack = title_stack(8);
    let s0 = stack.first().copied().unwrap_or(0) as u64;
    let s1 = stack.get(1).copied().unwrap_or(0) as u64;
    let key = fnv_hash(&[4, caller_rva as u64, u64::from(gameplay_reader), s0, s1]);
    if seen_once(key) {
        tracing::info!(
            caller = format_args!("{:#x}", PREFERRED + caller_rva),
            id,
            user,
            gameplay_reader,
            carry_scope = IN_CARRY_READ.with(Cell::get) > 0,
            callers = %fmt_stack(&stack),
            frame = larp_gpu::frame::current(),
            "carry probe: 0x50c420 first-binding lookup on 0xF2BB78BB"
        );
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn note_pair_icons(id: u16, user: u8, list: usize, flag: u32) {
    if !active() || record_hash(id, user) != Some(TARGET_HASH) {
        return;
    }
    let stack = title_stack(8);
    // SAFETY: `list` is the title icon list just filled by `0x1b4e3d0`.
    let (count, flags_byte, icon0) = unsafe {
        (
            crate::memcheck::read::<u32>(list + 0x18).unwrap_or(0),
            crate::memcheck::read::<u8>(list + 0x2c).unwrap_or(0),
            crate::memcheck::read::<u32>(list).unwrap_or(0),
        )
    };
    let s0 = stack.first().copied().unwrap_or(0) as u64;
    let key = fnv_hash(&[5, list as u64, u64::from(flag), u64::from(flags_byte), u64::from(icon0), s0]);
    if seen_once(key) {
        tracing::info!(
            id,
            user,
            list = format_args!("{list:#x}"),
            flag = format_args!("{flag:#x}"),
            count,
            icon0 = format_args!("{icon0:#x}"),
            list_flags = format_args!("{flags_byte:#04x}"),
            callers = %fmt_stack(&stack),
            frame = larp_gpu::frame::current(),
            "carry probe: 0x1b4e3d0 pair_icons on 0xF2BB78BB"
        );
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn note_icon_draw(list: usize, icon0: u32, list_flags: u8, hold_arg5: u8, hint_arg9: u8) {
    if !active() || (icon0 != TARGET_KEY_ICON && icon0 != TARGET_RING_ICON && icon0 != REPLACE_KEY_ICON && icon0 != REPLACE_RING_ICON) {
        return;
    }
    let stack = title_stack(8);
    let s0 = stack.first().copied().unwrap_or(0) as u64;
    let key = fnv_hash(&[6, list as u64, u64::from(icon0), u64::from(list_flags), u64::from(hold_arg5), s0]);
    if seen_once(key) {
        tracing::info!(
            list = format_args!("{list:#x}"),
            icon0 = format_args!("{icon0:#x}"),
            list_flags = format_args!("{list_flags:#04x}"),
            hold_arg5,
            hint_arg9,
            callers = %fmt_stack(&stack),
            frame = larp_gpu::frame::current(),
            "carry probe: 0x2a52d80 icon_draw on E/R keycap"
        );
    }
}

pub(crate) fn note_prompt_token(hash: u32, prompt: usize, world_or_widget: (usize, usize), text: &str) {
    if !any_on() || hash != TARGET_HASH {
        return;
    }
    let carry = is_carry_label(text);
    log_label("prompt token", text, carry, 0);
    if carry {
        CARRY_SEEN_US.store(now_us(), Ordering::Release);
        if world_or_widget.1 >= 0x1_0000 {
            // SAFETY: `world_or_widget.1` is the active world prompt in `0x47e480`.
            let _ = unsafe { update_carry_world(world_or_widget.1) };
        }
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = prompt;
    #[cfg(feature = "diagnostics")]
    {
        if !active() {
            return;
        }
        // SAFETY: `prompt` is the active prompt object on this builder thread.
        let (p_id, p_style, p_flags, p_pairs) = if prompt >= 0x1_0000 {
            unsafe {
                (
                    crate::memcheck::read::<u32>(prompt + 0x08).unwrap_or(0),
                    crate::memcheck::read::<u8>(prompt + 0x0c).unwrap_or(0),
                    crate::memcheck::read::<u32>(prompt + 0x30).unwrap_or(0),
                    crate::memcheck::read::<i32>(prompt + 0x84).unwrap_or(0),
                )
            }
        } else {
            (0, 0, 0, 0)
        };
        let stack = title_stack(8);
        let s0 = stack.first().copied().unwrap_or(0) as u64;
        let key = fnv_hash(&[7, u64::from(p_id), u64::from(p_style), u64::from(p_flags), s0]);
        if seen_once(key) {
            tracing::info!(
                prompt = format_args!("{prompt:#x}"),
                widget = format_args!("{:#x}", world_or_widget.0),
                world = format_args!("{:#x}", world_or_widget.1),
                p_id = format_args!("{p_id:#x}"),
                p_style = format_args!("{p_style:#04x}"),
                p_flags = format_args!("{p_flags:#x}"),
                p_pairs,
                text = %text,
                callers = %fmt_stack(&stack),
                frame = larp_gpu::frame::current(),
                "carry probe: prompt builder token on 0xF2BB78BB"
            );
        }
    }
}

/// `0x1d87150`: an inline token's icons (`rdx` = name, `r8` = its length,
/// `r9` = the icon list; 5 more on the stack). Tang's `prompttext` and
/// `keymapscreen` detour it; here only the carry split does (its own hook).
const TOKEN_ICONS: usize = 0x01d8_7150;
/// `push r14; push rsi; push rdi; push rbx`.
const TOKEN_ICONS_PROLOGUE: [u8; 5] = [0x41, 0x56, 0x56, 0x57, 0x53];
const TOKEN_ICONS_CODE: [u8; 0x30] = [
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x48, 0x31, 0xc0, 0x83, 0x3d, 0x0a, 0x0a, 0xdf,
    0x08, 0x00, 0x0f, 0x85, 0x1d, 0x01, 0x00, 0x00, 0x48, 0x89, 0xd7, 0x48, 0x89, 0xd1, 0x4c, 0x89,
    0xc2, 0x4c, 0x89, 0xce, 0x4d, 0x89, 0xc6, 0xe8, 0x34, 0xe7, 0xd3, 0xff, 0x89, 0xc1, 0x89, 0xc3,
];
/// The input icons' vtable: slot 0 is [`TOKEN_ICONS`].
const ICONS_VTABLE: usize = 0x062f_3370;
static ORIGINAL_TOKEN_ICONS: AtomicUsize = AtomicUsize::new(0);
type NineFn = unsafe extern "C" fn(usize, usize, usize, usize, usize, usize, usize, usize, usize) -> u64;

/// In place of `0x1d87150`: the title's, with the carry prompt's display
/// token turned back into `0xF2BB78BB`'s (and its list marked for the draw).
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn token_icons_hook(
    this: usize,
    name: usize,
    len: usize,
    list: usize,
    a5: usize,
    a6: usize,
    a7: usize,
    a8: usize,
    a9: usize,
) -> u64 {
    let original = ORIGINAL_TOKEN_ICONS.load(Ordering::Acquire);
    // SAFETY: the detour stored the copy before the hook could be reached; the
    // title's arguments, all nine forwarded (the name maybe our copy).
    unsafe {
        call_with_carry_token(name, len, list, |n, l| {
            std::mem::transmute::<usize, NineFn>(original)(this, n, l, list, a5, a6, a7, a8, a9)
        })
    }
}

/// Places [`token_icons_hook`]; `true` when placed.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
unsafe fn install_token_icons(base: usize) -> bool {
    if !bytes_match(base, TOKEN_ICONS, &TOKEN_ICONS_CODE) {
        tracing::warn!(
            at = format_args!("{:#x}", PREFERRED + TOKEN_ICONS),
            "carry remap: 0x1d87150 is not build 1.0.2.1's code: the carry prompt keeps the E icon"
        );
        return false;
    }
    // SAFETY: the slot read is inside the image (checked).
    let slot = (ICONS_VTABLE + 8 <= image_size(base)).then(|| unsafe { ((base + ICONS_VTABLE) as *const usize).read_unaligned() });
    if slot != Some(base + TOKEN_ICONS) {
        tracing::warn!("carry remap: the input icons' vtable 0x62f3370 slot 0 is not 0x1d87150: the carry prompt keeps the E icon");
        return false;
    }
    // SAFETY: whole instructions (pushes) without branches or RIP-relative
    // operands, at the function's entry.
    match unsafe { larp_loader::detour(base + TOKEN_ICONS, &TOKEN_ICONS_PROLOGUE, &[], token_icons_hook as *const () as usize, &ORIGINAL_TOKEN_ICONS) } {
        Ok(_) => true,
        Err(e) => {
            tracing::warn!(error = %e, "carry remap: 0x1d87150 hook not placed: the carry prompt keeps the E icon");
            false
        }
    }
}

/// # Safety
/// `base` is the mapped title image, installed after `mouselook` and `actionprobe`.
pub unsafe fn install(base: usize) {
    let trace = trace_enabled();
    if !trace && !*REMAP_ON {
        return;
    }
    let checks: [(&str, usize, &[u8]); 8] = [
        ("36d9460 (interaction option test)", INTERACT_OPT_TEST, &INTERACT_OPT_CODE),
        ("36da310 (interaction option exec)", INTERACT_OPT_EXEC, &INTERACT_OPT_EXEC_CODE),
        ("42d5d0 (prompt sub update)", PROMPT_SUB_UPDATE, &PROMPT_SUB_UPDATE_CODE),
        ("42d780 (prompt hold check)", PROMPT_HOLD_CHECK, &PROMPT_HOLD_CHECK_CODE),
        ("6ac680 (world hold progress)", WORLD_HOLD_PROGRESS, &WORLD_HOLD_PROGRESS_CODE),
        ("503a40 (interact target tick)", INTERACT_TARGET, &INTERACT_TARGET_CODE),
        ("4db8640 (value get +4)", VALUE_GET, &VALUE_GET_CODE),
        ("501bd10 (other get +0xc)", OTHER_GET, &OTHER_GET_CODE),
    ];
    if let Some(&(what, rva, _)) = checks.iter().find(|&&(_, rva, code)| !bytes_match(base, rva, code)) {
        tracing::warn!(
            at = format_args!("{:#x}", PREFERRED + rva),
            function = what,
            "carry probe: not build 1.0.2.1 code: skipped (LARP_CARRY_TRACE / LARP_CARRY_ON_R ignored)"
        );
        return;
    }
    let size = image_size(base);
    if ACTION_RECORDS + 8 > size || CURRENT_USER + 1 > size {
        tracing::warn!("carry probe: image too small for build 1.0.2.1 globals");
        return;
    }
    BASE.store(base, Ordering::Release);
    IMAGE_SIZE.store(size, Ordering::Release);
    VALUE_GET_VERIFIED_BASE.store(base, Ordering::Release);

    // SAFETY: verified entry prologues are clean instructions without branches or RIP operands.
    let hooks: [(&str, usize, &[u8], usize, &AtomicUsize); 8] = [
        ("36d9460", INTERACT_OPT_TEST, &INTERACT_OPT_PROLOGUE, opt_test_hook as *const () as usize, &ORIGINAL_OPT_TEST),
        ("36da310", INTERACT_OPT_EXEC, &INTERACT_OPT_EXEC_PROLOGUE, opt_exec_hook as *const () as usize, &ORIGINAL_OPT_EXEC),
        ("42d5d0", PROMPT_SUB_UPDATE, &PROMPT_SUB_UPDATE_PROLOGUE, sub_update_hook as *const () as usize, &ORIGINAL_SUB_UPDATE),
        ("42d780", PROMPT_HOLD_CHECK, &PROMPT_HOLD_CHECK_PROLOGUE, hold_check_hook as *const () as usize, &ORIGINAL_HOLD_CHECK),
        ("6ac680", WORLD_HOLD_PROGRESS, &WORLD_HOLD_PROGRESS_PROLOGUE, world_hold_hook as *const () as usize, &ORIGINAL_WORLD_HOLD),
        ("503a40", INTERACT_TARGET, &INTERACT_TARGET_PROLOGUE, interact_target_hook as *const () as usize, &ORIGINAL_INTERACT_TARGET),
        ("4db8640", VALUE_GET, &VALUE_GET_PROLOGUE, value_get_hook as *const () as usize, &ORIGINAL_VALUE_GET),
        ("501bd10", OTHER_GET, &OTHER_GET_PROLOGUE, other_get_hook as *const () as usize, &ORIGINAL_OTHER_GET),
    ];
    for (name, rva, prologue, hook, original) in hooks {
        if let Err(e) = unsafe { larp_loader::detour(base + rva, prologue, &[], hook, original) } {
            tracing::warn!(function = name, error = %e, "carry probe: detour install failed");
            return;
        }
    }
    INSTALLED.store(true, Ordering::Release);
    // The R icon on the carry prompt only: the token tagged (promptroute),
    // turned back here, the draw (keymapscreen) swapping the marked list.
    // SAFETY: as above.
    let icons = *REMAP_ON && crate::keymapscreen::icon_draw_hooked() && unsafe { install_token_icons(base) };
    if icons {
        mark_icon_hooks_ready();
    }
    tracing::info!(
        carry_icon_r = icons,
        target_hash = format_args!("{TARGET_HASH:#010x}"),
        trace,
        carry_on_r = *REMAP_ON,
        "carry probe: installed (LARP_CARRY_TRACE={}, LARP_CARRY_ON_R={})",
        trace,
        *REMAP_ON
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carry_label_matches_only_carry_prompts() {
        assert!(is_carry_label("扛起"));
        assert!(is_carry_label("扛起 "));
        assert!(is_carry_label("Carry"));
        assert!(is_carry_label("Carregar"));
        assert!(is_carry_label(" carregar  "));
        assert!(is_carry_label("Carregar corpo"));
        assert!(!is_carry_label("Carregarr"));
        assert!(!is_carry_label("Saquear"));
        assert!(!is_carry_label("Revistar"));
        assert!(!is_carry_label("Soltar"));
        assert!(!is_carry_label(""));
        assert!(!is_carry_label("搜刮"));
        assert!(!is_carry_label("丢下"));
        assert!(!is_carry_label("墨镜"));
        assert!(!is_carry_label("打开"));
    }

    #[test]
    fn hold_icon_swap_targets_only_hold_e_keycap() {
        INSTALLED.store(true, Ordering::Release);
        CARRY_SEEN_US.store(now_us(), Ordering::Release);

        let mut list = [0u8; 0x30];
        list[0..4].copy_from_slice(&TARGET_KEY_ICON.to_le_bytes());
        list[0x18..0x1c].copy_from_slice(&1u32.to_le_bytes());
        list[0x2c] = 0x09;

        // Without LARP_CARRY_ON_R (env not set in test), or if hold_arg5 == 0, or unmarked list, untouched.
        let list_addr = list.as_ptr() as usize;
        CARRY_DRAW_LIST.with(|c| c.set(list_addr));
        assert!(!override_hold_icon(list_addr, &mut list, 0));
        assert_eq!(u32::from_le_bytes(list[0..4].try_into().unwrap()), TARGET_KEY_ICON);
    }

    #[test]
    fn carry_token_bytes_rewrite_preserves_prefix_and_case() {
        let lower = rewrite_carry_token_bytes(b"INPUTHC_0xf2bb78ba").expect("0x lower");
        assert_eq!(&lower[..18], b"INPUTHC_0xf2bb78bb");
        assert_eq!(lower[18], 0);

        let upper = rewrite_carry_token_bytes(b"INPUTHC_F2BB78BA").expect("upper no 0x");
        assert_eq!(&upper[..16], b"INPUTHC_F2BB78BB");
        assert_eq!(upper[16], 0);

        assert!(rewrite_carry_token_bytes(b"INPUTHC_0xf2bb78bb").is_none());
        assert!(rewrite_carry_token_bytes(b"INPUT_LOOT3").is_none());
        assert!(rewrite_carry_token_bytes(b"INPUTHC_f2bb78ba_extra").is_none());
    }

    #[test]
    fn hold_icon_swap_ignores_other_lists_even_while_carry_window_active() {
        INSTALLED.store(true, Ordering::Release);
        CARRY_SEEN_US.store(now_us(), Ordering::Release);

        let mut other_list = [0u8; 0x30];
        other_list[0..4].copy_from_slice(&TARGET_KEY_ICON.to_le_bytes());
        other_list[0x18..0x1c].copy_from_slice(&1u32.to_le_bytes());
        other_list[0x2c] = 0x09;

        let carry_addr = 0xdead_beef_usize;
        CARRY_DRAW_LIST.with(|c| c.set(carry_addr));
        let other_addr = other_list.as_ptr() as usize;
        assert!(!override_hold_icon(other_addr, &mut other_list, 1));
        assert_eq!(u32::from_le_bytes(other_list[0..4].try_into().unwrap()), TARGET_KEY_ICON);
        // Tag was consumed on draw so a subsequent draw cannot inherit a stale mark.
        assert_eq!(CARRY_DRAW_LIST.with(Cell::get), 0);
    }

    #[test]
    fn focus_lost_clears_r_key_state() {
        R_PHYSICAL_DOWN.store(true, Ordering::Release);
        R_CUR_DOWN.store(true, Ordering::Release);
        R_PREV_DOWN.store(true, Ordering::Release);
        R_SUPPRESSED_DOWN.store(true, Ordering::Release);

        on_focus_lost();

        assert!(!R_PHYSICAL_DOWN.load(Ordering::Acquire));
        assert!(!R_CUR_DOWN.load(Ordering::Acquire));
        assert!(!R_PREV_DOWN.load(Ordering::Acquire));
        assert!(!R_SUPPRESSED_DOWN.load(Ordering::Acquire));
    }
}
