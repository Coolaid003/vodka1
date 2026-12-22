//! The native row of the key-mapping page (`crate::keymapscreen`, K4): the
//! page's rows made from a prefab of ours, registered in the title's prefab
//! registry and answered by the list's type -> prefab lookup, built only
//! from the title's own UI pieces (build 1.0.2.1, RVAs from the preferred
//! base `0x140000000`).
//!
//! Off by default: `LARP_KEYMAP_ROW_STAGE=0..2` (0 = the page's current
//! rows). The page runs the steps up to the one asked:
//! 1. build our prefabs from the title's own `GeneralInfo` prefab
//!    (`settings_menu/controls/list_items/settings_list_item_value`), load
//!    them with the title's own parser (`0x9df920`, the `MetaDataStore`'s
//!    memory load) and put them in the prefab registry (`0x18e4f70`),
//!    checked with its lookup (`0x225b130`);
//! 2. the page's rows get the type `LarpKeymapRow` (`+0x34`) and the list's
//!    type -> prefab lookup (`0x230eaa0`, detoured) answers our prefab for
//!    it: the copy of `GeneralInfo` (the page looks as today) or, with
//!    `LARP_KEYMAP_ROW_DESC=1`, the one whose value column shows the row's
//!    `Description` as rich text (the keys, as icons, on the right).
//!
//! **No prefab file is shipped.** When the title's `MetaDataStore` hands the
//! `GeneralInfo` prefab (an RBF0 document) to its parser, the detour on
//! `0x9df920` keeps a copy of those bytes ([`captured`]). Step 1 decodes it
//! (`larp_game::rbf0`) and applies the patch written below ([`patch_copy`],
//! [`patch_desc`]): a new `Id`, and for the value column one link
//! `Text <- Description` in place of `Converter`/`RawText <- Value`, with
//! `IsRichText`. Nothing else of the document changes.
//!
//! Every step is a function returning `Result<_, RowError>`; any failure logs
//! `keymap row: step N (<name>) failed: <reason> — page falls back to the
//! current single-column rows` at error level, the stage drops to 0 and the
//! page is rebuilt as before, the title keeps running. Each step's success
//! logs one `keymap row: step N ok ...` line per page opening. Every read
//! and write of the title's memory goes through `crate::memcheck`; every
//! hook compares build 1.0.2.1's bytes first; the row's type is written only
//! after its class is checked, on the thread that builds it.

use std::collections::HashSet;
use std::ffi::c_char;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use larp_game::rbf0::{self, Element, Node};

use crate::namehash::joaat;

// ---------------------------------------------------------------------------
// The title's functions and data in build 1.0.2.1.
// ---------------------------------------------------------------------------

const PREFERRED: usize = 0x1_4000_0000;

/// `0x9df920(&options, &object, bytes, size, name, info)`: loads an object
/// of the parser from memory (`PSIN` -> the PSO path, which has an `int3`;
/// else a `memory:` stream -> `0x9e00c0`). Up to the `PSIN` compare.
const LOAD: usize = 0x009d_f920;

const LOAD_CODE: [u8; 19] = [
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0x38, 0x01, 0x00, 0x00, 0x41, 0x81, 0x38, 0x50, 0x53, 0x49, 0x4e,
];
/// The first instructions of `0x9df920`, moved by the detour that keeps
/// the `GeneralInfo` prefab's bytes: `push r14; push rsi; push rdi; push
/// rbx; sub rsp, 0x138` (no branch, no RIP-relative operand).
const LOAD_PROLOGUE: [u8; 12] = [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0x38, 0x01, 0x00, 0x00];
/// `0x3243e0(structure, &{object, ...})`: the parser's post-load of an object
/// (its structure's `+0x7a` bit 2: the delegates `0x324570`/`0x324700`). The
/// `MetaDataStore` runs it from its slot 7 (`0x2221850`: `[block + 0x80]` =
/// the structure, the block's first word = the object) after placing a
/// load; `0x9df920` with the store's flags 6 does not. The runs: our
/// copy of `GeneralInfo` loaded without it showed no text, the title's own
/// prefab did.
const POST_LOAD: usize = 0x0032_43e0;

const POST_LOAD_CODE: [u8; 9] = [0x56, 0x57, 0x48, 0x81, 0xec, 0x88, 0x00, 0x00, 0x00];

/// The structure's flags (`+0x7a`, bit 2: has post-load work).
const STRUCT_FLAGS: usize = 0x7a;

/// `0x18e4f70(registry, prefab, &handle)`: puts a prefab in the registry.
const REGISTER: usize = 0x018e_4f70;

/// Up to the first `call` (whose target is relative).
const REGISTER_CODE: [u8; 0x2c] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28,
    0x8b, 0x6a, 0x58, 0x4c, 0x8b, 0x21, 0x44, 0x8b, 0x71, 0x08, 0x4c, 0x89, 0xc6, 0x48, 0x89, 0xd7,
    0x48, 0x89, 0xcb, 0x4c, 0x89, 0xe1, 0x44, 0x89, 0xf2, 0x41, 0x89, 0xe8,
];

/// `0x225b130(hash)`: the last prefab registered with that `Id` hash.
const FIND: usize = 0x0225_b130;

const FIND_CODE: [u8; 18] = [0x56, 0x48, 0x83, 0xec, 0x20, 0x89, 0xce, 0xe8, 0xb4, 0x03, 0x00, 0x00, 0x48, 0x8b, 0x08, 0x8b, 0x50, 0x08];

/// `0x225b4f0`: returns `[0x74fa580]` (the registry), what `FIND` calls.
const REGISTRY_OF: usize = 0x0225_b4f0;

const REGISTRY_OF_CODE: [u8; 8] = [0x48, 0x8b, 0x05, 0x89, 0xf0, 0x29, 0x05, 0xc3];

const REGISTRY: usize = 0x074f_a580;

/// A prefab's tree and its `Id` hash.
const PREFAB_TREE: usize = 0x18;

const PREFAB_ID_HASH: usize = 0x58;

/// The list's type -> prefab lookup (void, a leaf; `rcx` = map, `edx` =
/// default, `r8` = out, `r9d` = key; the same function a diagnostics probe
/// may log).
const LOOKUP: usize = 0x0230_eaa0;

/// `push rsi; push rdi; mov [r8], edx; test rcx, rcx` (the `je` after it
/// stays in place: the flags of the `test` survive the jump back).
const LOOKUP_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x41, 0x89, 0x10, 0x48, 0x85, 0xc9];

const LOOKUP_CODE: [u8; 0x30] = [
    0x56, 0x57, 0x41, 0x89, 0x10, 0x48, 0x85, 0xc9, 0x0f, 0x84, 0x97, 0x00, 0x00, 0x00, 0x44, 0x8b,
    0x59, 0x18, 0x45, 0x85, 0xdb, 0x0f, 0x84, 0x87, 0x00, 0x00, 0x00, 0x44, 0x89, 0xce, 0x48, 0x8b,
    0x41, 0x20, 0x45, 0x89, 0xca, 0x41, 0xff, 0xcb, 0x40, 0x80, 0xe6, 0x7f, 0x41, 0xc1, 0xea, 0x07,
];
/// `GeneralInfo`'s vtable (the class of the rows the page makes).
const GENERAL_INFO_VTABLE: usize = 0x061c_5fb0;
/// A settings row's type (the list's dictionary key) and `GeneralInfo`'s.
const ROW_TYPE: usize = 0x34;

const TYPE_GENERAL_INFO: u32 = 0x19dc_391b;

// ---------------------------------------------------------------------------
// Names and hashes.
// ---------------------------------------------------------------------------

/// joaat as written (the binding names and the dictionary keys keep case).
pub(crate) const fn hash_exact(name: &str) -> u32 {
    let bytes = name.as_bytes();
    let mut h: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        h = h.wrapping_add(bytes[i] as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// The rows' type (the list's dictionary key).
pub(crate) const TYPE_ROW: u32 = hash_exact("LarpKeymapRow");

// ---------------------------------------------------------------------------
// Our prefabs, built from the title's own `GeneralInfo`.
// ---------------------------------------------------------------------------

/// The title's own `GeneralInfo` prefab: its `Id` as written, and its hash.
const GENERAL_INFO_ID: &str = "settings_menu/controls/list_items/settings_list_item_value";
const GENERAL_INFO_PREFAB: u32 = joaat(GENERAL_INFO_ID);
/// The prefab documents the title's parser takes are smaller than this.
const MOST_PREFAB_BYTES: usize = 0x2_0000;

struct Prefab {
    file: &'static str,
    id: &'static str,
    /// Our document from the title's (`None`: not the document expected).
    build: fn(&Element) -> Option<Element>,
}

const P_COPY: usize = 0;
const P_DESC: usize = 1;

/// Our prefabs: the copy of `GeneralInfo` with an `Id` of ours (stage 2),
/// and the one whose value column shows the row's `Description`
/// (`LARP_KEYMAP_ROW_DESC=1`).
const PREFABS: [Prefab; 2] = [
    Prefab { file: "larp_generalinfo_copy", id: "larp/keymap/larp_generalinfo_copy", build: patch_copy },
    Prefab { file: "larp_keymap_desc", id: "larp/keymap/larp_keymap_desc", build: patch_desc },
];

/// The element named `name` (its `Name` child) anywhere under `e`.
fn named_mut<'a>(e: &'a mut Element, name: &str) -> Option<&'a mut Element> {
    if e.child("Name").and_then(Element::text_str) == Some(name) {
        return Some(e);
    }
    e.children.iter_mut().find_map(|c| match c {
        Node::Element(c) => named_mut(c, name),
        _ => None,
    })
}

/// The title's document with our `Id` (`<Id>`, the root's child).
fn with_id(title: &Element, id: &str) -> Option<Element> {
    if title.child("Id").and_then(Element::text_str) != Some(GENERAL_INFO_ID) {
        return None;
    }
    let mut ours = title.clone();
    *ours.child_mut("Id")? = Element::with_text("Id", id);
    Some(ours)
}

/// `larp_generalinfo_copy`: the title's `GeneralInfo` with our `Id` only.
fn patch_copy(title: &Element) -> Option<Element> {
    with_id(title, PREFABS[P_COPY].id)
}

/// `larp_keymap_desc`: the title's `GeneralInfo` with our `Id`, and its
/// value column (`TXT_Value`, column 3, right) bound to the row's
/// `Description` as rich text (icon tokens drawn): of its two links
/// (`BindingSet.LinkRequests.1.ConversionID <- Converter`, `RawText <-
/// Value`) the first is kept with its member `Text` and its source
/// `Description` (still `OPTIONAL_LINK`), the second goes, and
/// `IsRichText = True` is added last.
fn patch_desc(title: &Element) -> Option<Element> {
    let mut ours = with_id(title, PREFABS[P_DESC].id)?;
    let value = named_mut(&mut ours, "TXT_Value")?;
    let links = value.child_mut("BindingSet")?.child_mut("LinkRequests")?;
    if links.children.len() != 2 {
        return None;
    }
    links.children.truncate(1);
    let Node::Element(link) = &mut links.children[0] else { return None };
    let member = link.child_mut("MemberPath")?.child_mut("Path")?;
    if member.text_str() != Some("BindingSet.LinkRequests.1.ConversionID") {
        return None;
    }
    *member = Element::with_text("Path", "Text");
    let source = link.child_mut("BindingSetup")?.child_mut("Path")?;
    if source.text_str() != Some("Converter") {
        return None;
    }
    *source = Element::with_text("Path", "Description");
    if value.child("IsRichText").is_some() || value.children.iter().any(|n| n.name() == "IsRichText") {
        return None;
    }
    value.children.push(Node::Bool("IsRichText".into(), true));
    Some(ours)
}

/// The bytes of the title's `GeneralInfo` prefab, kept by [`load_hook`]
/// when its `MetaDataStore` hands them to the parser.
static CAPTURED: Mutex<Option<Vec<u8>>> = Mutex::new(None);

/// What [`load_hook`] kept (`None`: the title has not loaded it yet).
fn captured() -> Option<Vec<u8>> {
    CAPTURED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Whether `bytes` is the RBF0 document of the title's `GeneralInfo`.
fn is_general_info(bytes: &[u8]) -> bool {
    bytes.starts_with(b"RBF0") && bytes.windows(GENERAL_INFO_ID.len()).any(|w| w == GENERAL_INFO_ID.as_bytes())
}

static ORIGINAL_LOAD: AtomicUsize = AtomicUsize::new(0);

/// In place of `0x9df920`: keeps a copy of the `GeneralInfo` document the
/// title loads (once), then the title's load.
unsafe extern "C" fn load_hook(options: *const LoadOptions, out: *mut usize, bytes: *const u8, size: i32, name: *const c_char, info: *mut u8) {
    let len = usize::try_from(size).unwrap_or(0);
    if !bytes.is_null() && (0x10..MOST_PREFAB_BYTES).contains(&len) && CAPTURED.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
        let mut copy = vec![0u8; len];
        // SAFETY: the buffer the title's `MetaDataStore` hands its parser for
        // this call (title memory no Rust value owns or borrows, alive until
        // the call returns, which is after this read); `copy` is ours.
        let read = unsafe { crate::memcheck::read_bytes(bytes as usize, &mut copy) };
        if read && is_general_info(&copy) {
            tracing::info!(bytes = len, "keymap row: the title's GeneralInfo prefab kept (its parser's load 0x9df920): our prefabs are built from it");
            *CAPTURED.lock().unwrap_or_else(|e| e.into_inner()) = Some(copy);
        }
    }
    let original = ORIGINAL_LOAD.load(Ordering::Acquire);
    // SAFETY: the detour stored the copy before the hook could be reached;
    // the title's own arguments.
    unsafe { std::mem::transmute::<usize, LoadFn>(original)(options, out, bytes, size, name, info) }
}

/// Our prefab `index` as an RBF0 document, from the kept `GeneralInfo`.
fn built(index: usize) -> Result<Vec<u8>, RowError> {
    let p = &PREFABS[index];
    let title = captured().ok_or_else(|| RowError::new(1, "the title has not loaded its GeneralInfo prefab yet (0x9df920 never saw it)"))?;
    let doc = rbf0::decode(&title).map_err(|e| RowError::new(1, format!("the title's GeneralInfo prefab is not RBF0 as expected: {e}")))?;
    let ours = (p.build)(&doc).ok_or_else(|| RowError::new(1, format!("{}: the title's GeneralInfo prefab is not laid out as expected (the patch was not applied)", p.file)))?;
    rbf0::encode(&ours).ok_or_else(|| RowError::new(1, format!("{}: could not be written", p.file)))
}
/// `LARP_KEYMAP_ROW_ORIGINAL=1` at stage 2: the row type gets the title's
/// own `GeneralInfo` prefab, not our loaded copy (tells the lookup from our
/// load: a run showed no text with the copy).
static ORIGINAL: LazyLock<bool> =
    LazyLock::new(|| larp_core::switch::on("LARP_KEYMAP_ROW_ORIGINAL"));

/// `LARP_KEYMAP_ROW_DESC=1` at stage 2: the rows get `larp_keymap_desc`,
/// the keys in the row's `Description` shown on the right.
static DESC_VALUE: LazyLock<bool> =
    LazyLock::new(|| larp_core::switch::on("LARP_KEYMAP_ROW_DESC"));

/// The keys are the rows' `Description` (shown on the right).
pub(crate) fn desc_value() -> bool {
    stage() == 2 && *DESC_VALUE && !*ORIGINAL
}

const STEP_NAMES: [&str; 3] = ["", "load and register the prefabs", "row type -> our prefab (0x230eaa0)"];

/// How long the check of step 2 waits for the title after the page shows
/// its rows.
const CHECK_AFTER: Duration = Duration::from_millis(2_000);

// ---------------------------------------------------------------------------
// Errors.
// ---------------------------------------------------------------------------

/// A step that could not be done, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RowError {
    pub step: u8,
    pub reason: String,
}

impl RowError {
    fn new(step: u8, reason: impl Into<String>) -> Self {
        Self { step, reason: reason.into() }
    }
}

impl std::fmt::Display for RowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = STEP_NAMES.get(usize::from(self.step)).copied().unwrap_or("?");
        write!(f, "step {} ({name}) failed: {}", self.step, self.reason)
    }
}

/// The step that failed (0 = none): the page is back to the current rows.
static FAILED: AtomicU8 = AtomicU8::new(0);

/// Logs the failure (the first only; later ones at debug), drops the stage
/// to 0 and asks the page to be built again in the current layout.
fn fail(e: &RowError) {
    if FAILED.compare_exchange(0, e.step.max(1), Ordering::AcqRel, Ordering::Acquire).is_ok() {
        tracing::error!("keymap row: {e} — page falls back to the current single-column rows");
        crate::keymapscreen::request_rebuild();
    } else {
        tracing::debug!("keymap row: {e} (already back to the current rows)");
    }
}

/// One `keymap row: step N ok ...` line per page opening.
fn ok_once(step: u8, line: impl FnOnce() -> String) {
    let first = SAID_OK.lock().unwrap_or_else(|e| e.into_inner()).insert(step);
    if first {
        tracing::info!("keymap row: step {step} ok: {}", line());
    }
}

static SAID_OK: LazyLock<Mutex<HashSet<u8>>> = LazyLock::new(Default::default);

// ---------------------------------------------------------------------------
// The stage.
// ---------------------------------------------------------------------------

fn parse_stage(v: Option<&str>) -> Result<u8, String> {
    match v.map(str::trim) {
        None | Some("") => Ok(0),
        Some(s) => match s.parse::<u8>() {
            Ok(n) if n <= 2 => Ok(n),
            _ => Err(format!("LARP_KEYMAP_ROW_STAGE={s:?} is not 0..2")),
        },
    }
}

static CONFIGURED: LazyLock<u8> = LazyLock::new(|| {
    match parse_stage(std::env::var("LARP_KEYMAP_ROW_STAGE").ok().as_deref()) {
        Ok(n) => n,
        Err(why) => {
            tracing::warn!("keymap row: {why}: stage 0 (the current rows)");
            0
        }
    }
});

/// Installed (the page's module is on and the hooks asked by the stage are in).
static INSTALLED: AtomicBool = AtomicBool::new(false);

static BASE: AtomicUsize = AtomicUsize::new(0);

/// The stage in force: the one asked, or 0 when not installed or a step failed.
pub(crate) fn stage() -> u8 {
    if !INSTALLED.load(Ordering::Acquire) || FAILED.load(Ordering::Acquire) != 0 {
        return 0;
    }
    *CONFIGURED
}

fn base() -> usize {
    BASE.load(Ordering::Acquire)
}

fn image_size(base: usize) -> usize {
    // SAFETY: a mapped image keeps its headers.
    unsafe {
        let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
        ((nt + 0x50) as *const u32).read_unaligned() as usize
    }
}

fn bytes_match(base: usize, rva: usize, expected: &[u8]) -> bool {
    if rva.saturating_add(expected.len()) > image_size(base) {
        return false;
    }
    // SAFETY: inside the mapped image, whose headers gave its size.
    unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) == expected }
}

/// # Safety
/// `at`: title memory (or 0) that no Rust value owns
/// or borrows, of objects alive for the call (on the UI thread), as
/// `crate::memcheck::read` requires.
unsafe fn peek<T: crate::memcheck::Plain>(at: usize) -> Option<T> {
    // SAFETY: `at` as the caller promised (# Safety);
    // every other address is the title's image or an object read out of it,
    // read through `crate::memcheck`'s checked copies.
    unsafe {
        crate::memcheck::read::<T>(at)
    }
}

/// # Safety
/// `at`: title memory (or 0) that no Rust value owns
/// or borrows, of objects alive for the call (on the UI thread), as
/// `crate::memcheck::read` requires.
unsafe fn hex_bytes(at: usize, len: usize) -> String {
    // SAFETY: `at` as the caller promised (# Safety);
    // every other address is the title's image or an object read out of it,
    // read through `crate::memcheck`'s checked copies.
    unsafe {
        let mut buf = vec![0u8; len];
        if at == 0 || !crate::memcheck::read_bytes(at, &mut buf) {
            return "unreadable".to_owned();
        }
        buf.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
    }
}

// ---------------------------------------------------------------------------
// Install (from `crate::keymapscreen::install`, its hooks placed).
// ---------------------------------------------------------------------------

static ORIGINAL_LOOKUP: AtomicUsize = AtomicUsize::new(0);

/// Whether this module took the list's lookup `0x230eaa0` (then a diagnostics probe of
/// it goes through [`lookup_hook`] instead of its own detour).
pub(crate) fn owns_lookup() -> bool {
    ORIGINAL_LOOKUP.load(Ordering::Acquire) != 0
}
/// Step 1's install part: the functions it calls are build 1.0.2.1's.
fn step1_install(base: usize) -> Result<(), RowError> {
    let checks: [(&str, usize, &[u8]); 5] = [
        ("9df920 (load from memory)", LOAD, &LOAD_CODE),
        ("3243e0 (the parser's post-load)", POST_LOAD, &POST_LOAD_CODE),
        ("18e4f70 (register a prefab)", REGISTER, &REGISTER_CODE),
        ("225b130 (find a prefab)", FIND, &FIND_CODE),
        ("225b4f0 (the registry)", REGISTRY_OF, &REGISTRY_OF_CODE),
    ];
    for (what, rva, code) in checks {
        if !bytes_match(base, rva, code) {
            return Err(RowError::new(1, format!("{what} at {:#x} is not build 1.0.2.1's code", PREFERRED + rva)));
        }
    }
    if REGISTRY + 8 > image_size(base) {
        return Err(RowError::new(1, "the image is too small for build 1.0.2.1"));
    }
    // The detour that keeps the title's GeneralInfo prefab (whole
    // instructions without branches or RIP-relative operands).
    // SAFETY: the caller's promise (no title thread yet).
    unsafe { larp_loader::detour(base + LOAD, &LOAD_PROLOGUE, &[], load_hook as *const () as usize, &ORIGINAL_LOAD) }
        .map_err(|e| RowError::new(1, format!("0x9df920 not detoured: {e}")))
}

/// Step 2's install part: the lookup detoured.
fn step2_install(base: usize) -> Result<(), RowError> {
    if !bytes_match(base, LOOKUP, &LOOKUP_CODE) {
        return Err(RowError::new(2, format!("0x230eaa0 at {:#x} is not build 1.0.2.1's code", PREFERRED + LOOKUP)));
    }
    // SAFETY: the caller's promise (no title thread yet); whole instructions
    // without branches or RIP-relative operands.
    unsafe {
        larp_loader::detour(
            base + LOOKUP,
            &LOOKUP_PROLOGUE,
            &[],
            lookup_hook as *const () as usize,
            &ORIGINAL_LOOKUP,
        )
    }
    .map_err(|e| RowError::new(2, format!("0x230eaa0 not detoured: {e}")))
}
/// Places what the stage asks (`LARP_KEYMAP_ROW_STAGE`), after the page's own
/// hooks. Any check that fails is that step's failure: stage 0.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub(crate) unsafe fn install(base: usize) {
    BASE.store(base, Ordering::Release);
    let asked = *CONFIGURED;
    if asked == 0 {
        return;
    }
    LazyLock::force(&ORIGINAL);
    LazyLock::force(&DESC_VALUE);
    let mut placed = Vec::new();
    let run = |step: u8, f: fn(usize) -> Result<(), RowError>, placed: &mut Vec<u8>| -> Result<(), RowError> {
        if asked >= step {
            f(base)?;
            placed.push(step);
        }
        Ok(())
    };
    let result = run(1, step1_install, &mut placed)
        .and_then(|()| run(2, step2_install, &mut placed));
    if let Err(e) = result {
        // Nothing of ours is in the title's objects yet: the hooks already
        // placed only pass through at stage 0.
        INSTALLED.store(true, Ordering::Release);
        fail(&e);
        return;
    }
    INSTALLED.store(true, Ordering::Release);
    tracing::info!(
        stage = asked,
        hooks = ?placed,
        lookup = owns_lookup(),
        original = *ORIGINAL,
        desc_value = *DESC_VALUE,
        "keymap row: installed (LARP_KEYMAP_ROW_STAGE): the page runs the steps up to this one"
    );
}

// ---------------------------------------------------------------------------
// Step 1: build, load and register the prefabs (UI thread, at the page's opening).
// ---------------------------------------------------------------------------

/// `MetaDataStore`'s options for a load (`0x2221bb0` for its store):
/// no expected type, flags 6, not a resource, mode 1.
#[repr(C)]
struct LoadOptions {
    kind: u64,
    flags: u32,
    raw: u32,
    mode: u32,
    pad: u32,
}

type LoadFn = unsafe extern "C" fn(*const LoadOptions, *mut usize, *const u8, i32, *const c_char, *mut u8);

type RegisterFn = unsafe extern "C" fn(usize, usize, *mut u32) -> u64;

type FindFn = unsafe extern "C" fn(u32) -> usize;

type PostLoadFn = unsafe extern "C" fn(usize, *const u64);

/// 0 = not tried, 1 = loaded and registered, 2 = failed.
static LOADED: AtomicU8 = AtomicU8::new(0);

/// Our prefabs' objects (kept for the session: the registry holds them).
static OBJECTS: Mutex<[usize; PREFABS.len()]> = Mutex::new([0; PREFABS.len()]);
fn step1_load_and_register() -> Result<[usize; PREFABS.len()], RowError> {
    // SAFETY: every address here is the title's image or an object read out
    // of it (its globals, its live UI objects), read through
    // `crate::memcheck`'s checked copies; no Rust value owns that memory.
    unsafe {
        let base = base();
        if base == 0 {
            return Err(RowError::new(1, "not installed"));
        }
        let registry = peek::<usize>(base + REGISTRY).unwrap_or(0);
        if registry == 0 || !crate::memcheck::readable(registry, 0x10) {
            return Err(RowError::new(1, "the prefab registry [0x74fa580] is not made yet"));
        }
        // SAFETY: the title's functions (bytes compared at install).
        let (load, register, find) = {
            (
                std::mem::transmute::<usize, LoadFn>(base + LOAD),
                std::mem::transmute::<usize, RegisterFn>(base + REGISTER),
                std::mem::transmute::<usize, FindFn>(base + FIND),
            )
        };
        let mut objects = [0usize; PREFABS.len()];
        for (i, p) in PREFABS.iter().enumerate() {
            let id = joaat(p.id);
            // SAFETY: the registry's lookup, on the UI thread.
            let already = find(id);
            if already != 0 {
                objects[i] = already;
                continue;
            }
            let bytes = built(i)?;
            let len = i32::try_from(bytes.len()).map_err(|_| RowError::new(1, format!("{} is too big", p.file)))?;
            let options = LoadOptions { kind: 0, flags: 6, raw: 1, mode: 1, pad: 0 };
            let mut info = [0u64; 0x20];
            let mut structure = 0usize;
            let mut name = p.file.as_bytes().to_vec();
            name.push(0);
            // SAFETY: the title's memory load as its `MetaDataStore` calls it
            // (`0x2221460`), on a title thread with its parser ready (the
            // settings screen is up); the bytes are RBF0 (built by `larp_game::rbf0`,
            // never `PSIN`), ours and alive for the call; the info block is bigger than the
            // parser writes (`+0x7e`).
            {
                load(&options, &mut structure, bytes.as_ptr(), len, name.as_ptr().cast(), info.as_mut_ptr().cast());
            }
            // `0x9e00c0` (a run with the cells: "+0x18 = 0" was read on this):
            // `*out` gets the parser's structure of the root type (`lStack_90`,
            // in: the expected type), the object itself goes to `info[0]` (and
            // `info[4]`), `info+8` = success.
            let object = info[0] as usize;
            let ok = info[1] as u8 != 0;
            let type_hash = if structure != 0 { peek::<u32>(structure + 0x68) } else { None };
            if !ok || object == 0 {
                return Err(RowError::new(
                    1,
                    format!(
                        "the title's parser gave no object for {} (0x9df920, {} bytes; structure {structure:#x} type {:?}, info [{:#x} {:#x}])",
                        p.file,
                        bytes.len(),
                        type_hash.map(|h| format!("{h:#010x}")),
                        info[0],
                        info[1]
                    ),
                ));
            }
            // The post-load the store runs after placing a load (its slot 7):
            // the structure, and a block whose first word is the object.
            let struct_flags = peek::<u16>(structure + STRUCT_FLAGS).unwrap_or(0);
            if structure != 0 && crate::memcheck::readable(structure, 0x80) {
                // SAFETY: the title's post-load (bytes compared at install) with
                // the structure the parser just gave and our info block holding
                // the object, on the thread that loaded it.
                std::mem::transmute::<usize, PostLoadFn>(base + POST_LOAD)(structure, info.as_ptr());
            }
            tracing::info!(
                "keymap row: {}: loaded {object:#x}, structure {structure:#x} type {:?} flags {struct_flags:#06x} (post-load {}), then 0x3243e0",
                p.file,
                type_hash.map(|h| format!("{h:#010x}")),
                if struct_flags & 2 != 0 { "has work" } else { "nothing to do" }
            );
            let tree = peek::<usize>(object + PREFAB_TREE).unwrap_or(0);
            if tree == 0 {
                return Err(RowError::new(
                    1,
                    format!(
                        "{}: the prefab {object:#x} has no tree (+0x18 = 0; structure {structure:#x} type {:?}); object bytes [{}]",
                        p.file,
                        type_hash.map(|h| format!("{h:#010x}")),
                        hex_bytes(object, 0x60)
                    ),
                ));
            }
            let got = peek::<u32>(object + PREFAB_ID_HASH);
            if got != Some(id) {
                return Err(RowError::new(
                    1,
                    format!("{}: its Id hash +0x58 is {:?}, not joaat({}) = {id:#010x} (L5)", p.file, got.map(|h| format!("{h:#010x}")), p.id),
                ));
            }
            let mut handle = [0u32; 4];
            // SAFETY: the registry `[0x74fa580]` with a whole prefab of the
            // title's class, on the UI thread (the list's lookups run there).
            register(registry, object, handle.as_mut_ptr());
            // SAFETY: as above.
            let found = find(id);
            if found != object {
                return Err(RowError::new(1, format!("{}: the registry gives {found:#x} for {id:#010x}, not {object:#x}", p.file)));
            }
            objects[i] = object;
        }
        Ok(objects)
    }
}

/// Step 1 once (at the page's opening, or the first list build of the
/// separate tab); later calls say whether it is done.
pub(crate) fn prepare() -> bool {
    if stage() < 1 {
        return false;
    }
    match LOADED.load(Ordering::Acquire) {
        1 => return true,
        2 => return false,
        _ => {}
    }
    match step1_load_and_register() {
        Ok(objects) => {
            *OBJECTS.lock().unwrap_or_else(|e| e.into_inner()) = objects;
            LOADED.store(1, Ordering::Release);
            let list: Vec<String> =
                PREFABS.iter().zip(objects).map(|(p, o)| format!("{} {:#010x} at {o:#x}", p.file, joaat(p.id))).collect();
            ok_once(1, || format!("{} prefabs loaded by the title's parser and registered: {}", PREFABS.len(), list.join(", ")));
            true
        }
        Err(e) => {
            LOADED.store(2, Ordering::Release);
            fail(&e);
            false
        }
    }
}

// ---------------------------------------------------------------------------
// Step 2: the rows' type and the lookup.
// ---------------------------------------------------------------------------

/// The `Id` hash the lookup answers for `TYPE_ROW` (0 = none: the title's
/// own answer). Kept after a failure while rows of our type may be alive.
static ROW_PREFAB: AtomicU32 = AtomicU32::new(0);

static LOOKUPS_OURS: AtomicU64 = AtomicU64::new(0);

static ROWS_ADOPTED: AtomicU64 = AtomicU64::new(0);

type LookupFn = unsafe extern "C" fn(usize, u32, *mut u32, u32);
/// In place of `0x230eaa0`: our row type gets our prefab, any other key the
/// title's lookup.
unsafe extern "C" fn lookup_hook(map: usize, default: u32, out: *mut u32, key: u32) {
    let ours = if key == TYPE_ROW { ROW_PREFAB.load(Ordering::Acquire) } else { 0 };
    if ours != 0 && !out.is_null() {
        // SAFETY: the caller's out value (a local of `0x230e990`), which the
        // title's own first instruction writes.
        unsafe { out.write(ours) };
        LOOKUPS_OURS.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let original = ORIGINAL_LOOKUP.load(Ordering::Acquire);
    // SAFETY: the detour stored the copy before the hook could be reached;
    // the title's own arguments.
    unsafe { std::mem::transmute::<usize, LookupFn>(original)(map, default, out, key) };
}

/// # Safety
/// `row`: title memory (or 0) that no Rust value owns
/// or borrows, of objects alive for the call (on the UI thread), as
/// `crate::memcheck::read` requires.
unsafe fn step2_adopt(row: usize, st: u8) -> Result<(), RowError> {
    // SAFETY: `row` as the caller promised (# Safety);
    // every other address is the title's image or an object read out of it,
    // read through `crate::memcheck`'s checked copies.
    unsafe {
        let base = base();
        if peek::<usize>(row) != Some(base + GENERAL_INFO_VTABLE) || peek::<u32>(row + ROW_TYPE) != Some(TYPE_GENERAL_INFO) {
            return Err(RowError::new(2, format!("the row {row:#x} is not a GeneralInfo made by 0x239fb60")));
        }
        let objects = *OBJECTS.lock().unwrap_or_else(|e| e.into_inner());
        let which = if *DESC_VALUE { P_DESC } else { P_COPY };
        if objects.get(which).copied().unwrap_or(0) == 0 {
            return Err(RowError::new(2, format!("the prefab {} is not registered", PREFABS[which].file)));
        }
        let answer = if st == 2 && *ORIGINAL { GENERAL_INFO_PREFAB } else { joaat(PREFABS[which].id) };
        ROW_PREFAB.store(answer, Ordering::Release);
        // A GeneralInfo row of the title's pool (class checked), on the UI
        // thread that is building it: its type, through the guarded write.
        if !crate::memcheck::write(row + ROW_TYPE, TYPE_ROW) {
            return Err(RowError::new(2, format!("the row {row:#x} cannot be written")));
        }
        Ok(())
    }
}

/// Steps 2 and 3 for a row `crate::keymapscreen` just made (`0x239fb60`, its
/// `+0x38`/`+0x40` called, our kind written), on the UI thread. A failure
/// drops the stage (the rows made from then on are the current ones, and
/// the page is built again).
///
/// # Safety
/// `row`: title memory (or 0) that no Rust value owns or borrows, of an
/// object alive for the call (on the UI thread), as `crate::memcheck::read`
/// requires.
pub(crate) unsafe fn adopt_row(row: usize) {
    // SAFETY: `row` as the caller promised (# Safety); every other address
    // is the title's image or an object read out of it, read through
    // `crate::memcheck`'s checked copies.
    unsafe {
        let st = stage();
        if st < 2 || !prepare() {
            return;
        }
        match step2_adopt(row, st) {
            Ok(()) => {
                ROWS_ADOPTED.fetch_add(1, Ordering::Relaxed);
            }
            Err(e) => fail(&e),
        }
    }
}

/// The menu pointer's look: the focused item's rect and the top widget's
/// (any stage; reads nothing).
pub(crate) fn note_focus_rect(item: [f32; 4], canvas: [f32; 4]) {
    if !(item[2].is_finite() && canvas[2].is_finite() && item[2] > 0.0 && canvas[2] > 0.0) {
        return;
    }
    *FOCUS_WIDTH.lock().unwrap_or_else(|e| e.into_inner()) = Some((item[2] / canvas[2], Instant::now()));
}

/// A row of the page: the title's `GeneralInfo` class (our prefab is laid
/// out on the same class; only the row's type differs).
pub(crate) fn is_row_vtable(vt: usize) -> bool {
    let base = base();
    base != 0 && vt == base + GENERAL_INFO_VTABLE
}

// ---------------------------------------------------------------------------
// The focused row's width (the menu pointer's looks), for the wide page.
// ---------------------------------------------------------------------------

/// The focused item's width as a share of the screen's top widget, from the
/// menu pointer's look on the focused screen, and when (the wide page
/// compares the Controls tab's row with its own).
static FOCUS_WIDTH: Mutex<Option<(f32, Instant)>> = Mutex::new(None);

/// The last focused item's width share.
pub(crate) fn focus_width() -> Option<f32> {
    FOCUS_WIDTH.lock().unwrap_or_else(|e| e.into_inner()).map(|(w, _)| w)
}

/// The focused item's width share noted after `since` (a little after, so
/// the rebuilt list is the one measured).
pub(crate) fn focus_width_since(since: Instant) -> Option<f32> {
    FOCUS_WIDTH
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .filter(|&(_, at)| at > since + Duration::from_millis(300))
        .map(|(w, _)| w)
}

// ---------------------------------------------------------------------------
// The page's life (from `crate::keymapscreen`'s screen update, UI thread).
// ---------------------------------------------------------------------------

static PAGE_SINCE: Mutex<Option<Instant>> = Mutex::new(None);

static CHECKED: AtomicU8 = AtomicU8::new(0);
/// The page was opened: the checks start again, one ok line per step.
pub(crate) fn on_page_open() {
    SAID_OK.lock().unwrap_or_else(|e| e.into_inner()).clear();
    *PAGE_SINCE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    CHECKED.store(0, Ordering::Release);
    LOOKUPS_OURS.store(0, Ordering::Relaxed);
    ROWS_ADOPTED.store(0, Ordering::Relaxed);
    if stage() >= 1 {
        prepare();
    }
}

fn step2_check(elapsed: Duration) -> Result<bool, RowError> {
    let lookups = LOOKUPS_OURS.load(Ordering::Relaxed);
    if lookups > 0 {
        ok_once(2, || {
            format!(
                "{} rows typed LarpKeymapRow {TYPE_ROW:#010x}; the list asked for it {lookups} times -> prefab {:#010x}",
                ROWS_ADOPTED.load(Ordering::Relaxed),
                ROW_PREFAB.load(Ordering::Acquire)
            )
        });
        return Ok(true);
    }
    if elapsed >= CHECK_AFTER {
        return Err(RowError::new(
            2,
            format!(
                "the list never asked 0x230eaa0 for LarpKeymapRow in {} ms ({} rows typed; L2: the item's key is not the row's +0x34?)",
                elapsed.as_millis(),
                ROWS_ADOPTED.load(Ordering::Relaxed)
            ),
        ));
    }
    Ok(false)
}

/// Each screen update while the page shows its rows: the check of step 2
/// (it waits [`CHECK_AFTER`] for the title).
pub(crate) fn frame() {
    if stage() < 2 || CHECKED.load(Ordering::Acquire) != 0 {
        return;
    }
    let elapsed = {
        let mut since = PAGE_SINCE.lock().unwrap_or_else(|e| e.into_inner());
        since.get_or_insert_with(Instant::now).elapsed()
    };
    match step2_check(elapsed) {
        Ok(true) => CHECKED.store(1, Ordering::Release),
        Ok(false) => {}
        Err(e) => fail(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A document laid out as the title's `GeneralInfo` (the nodes the
    /// patch reads, with the value column's two links).
    fn general_info() -> Element {
        let path = |p: &str| Element::with_children("MemberPath", vec![
            Node::Element(Element::with_text("PathType", "PATH_LOCAL")),
            Node::Element(Element::with_text("Path", p)),
        ]);
        let link = |member: &str, source: &str| Element::with_children("Item", vec![
            Node::Element(path(member)),
            Node::Element(Element::with_children("BindingSetup", vec![Node::Element(Element::with_text("Path", source))])),
            Node::Element(Element::with_text("LinkAttributes", "OPTIONAL_LINK")),
        ]);
        let value = Element::with_children("Item", vec![
            Node::Element(Element::with_children("BindingSet", vec![Node::Element(Element::with_children(
                "LinkRequests",
                vec![Node::Element(link("BindingSet.LinkRequests.1.ConversionID", "Converter")), Node::Element(link("RawText", "Value"))],
            ))])),
            Node::Int("column".into(), 3),
            Node::Element(Element::with_text("Name", "TXT_Value")),
            Node::Element(Element::with_text("HAlign", "RIGHT")),
        ]);
        Element::with_children("rage__fwuiPrefab", vec![
            Node::Element(Element::with_text("Id", GENERAL_INFO_ID)),
            Node::Element(Element::with_children("PrefabObject", vec![Node::Element(value)])),
        ])
    }

    #[test]
    fn the_copy_changes_the_id_only() {
        let title = general_info();
        let copy = patch_copy(&title).unwrap();
        assert_eq!(copy.child("Id").and_then(Element::text_str), Some(PREFABS[P_COPY].id));
        assert_eq!(copy.child("PrefabObject"), title.child("PrefabObject"));
    }

    #[test]
    fn the_desc_prefab_binds_the_value_column_to_the_description() {
        let ours = patch_desc(&general_info()).unwrap();
        assert_eq!(ours.child("Id").and_then(Element::text_str), Some(PREFABS[P_DESC].id));
        let value = ours.child("PrefabObject").and_then(|o| o.child("Item")).unwrap();
        let links = value.child("BindingSet").and_then(|b| b.child("LinkRequests")).unwrap();
        assert_eq!(links.children.len(), 1);
        let Node::Element(link) = &links.children[0] else { panic!("an element") };
        assert_eq!(link.child("MemberPath").and_then(|m| m.child("Path")).and_then(Element::text_str), Some("Text"));
        assert_eq!(link.child("BindingSetup").and_then(|m| m.child("Path")).and_then(Element::text_str), Some("Description"));
        assert_eq!(link.child("LinkAttributes").and_then(Element::text_str), Some("OPTIONAL_LINK"));
        assert_eq!(value.children.last(), Some(&Node::Bool("IsRichText".into(), true)));
        // Encoded, decoded: the same document.
        let bytes = rbf0::encode(&ours).unwrap();
        assert_eq!(rbf0::decode(&bytes).unwrap(), ours);
    }

    #[test]
    fn another_document_is_not_patched() {
        let mut other = general_info();
        *other.child_mut("Id").unwrap() = Element::with_text("Id", "settings_menu/other");
        assert!(patch_copy(&other).is_none());
        assert!(patch_desc(&other).is_none());
        let mut one_link = general_info();
        let value = named_mut(&mut one_link, "TXT_Value").unwrap();
        value.child_mut("BindingSet").unwrap().child_mut("LinkRequests").unwrap().children.pop();
        assert!(patch_desc(&one_link).is_none());
        assert!(!is_general_info(b"RBF0 settings_menu/other"));
        assert!(is_general_info(&rbf0::encode(&general_info()).unwrap()));
    }

    #[test]
    fn hashes_and_stages() {
        assert_eq!(TYPE_ROW, 0x8dbf_09c0);
        assert_eq!(hash_exact("GeneralInfo"), TYPE_GENERAL_INFO);
        assert_eq!(GENERAL_INFO_PREFAB, 0xc454_e1e9);
        assert_eq!(parse_stage(None), Ok(0));
        assert_eq!(parse_stage(Some(" 2 ")), Ok(2));
        assert!(parse_stage(Some("3")).is_err());
        assert!(parse_stage(Some("x")).is_err());
        assert_eq!(RowError::new(2, "no row").to_string(), "step 2 (row type -> our prefab (0x230eaa0)) failed: no row");
        assert_eq!(stage(), 0);
    }
}
