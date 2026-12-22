//! The menu pointer: the title's UI tree: widgets, navigations, behaviours and rects (checked reads).

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// `uiScreenNavigationBehavior`'s vtable and its slots 0..2 in build 1.0.2.1.
pub const NAV_VTABLE: usize = 0x061b_9f10;
pub const FOCUSED_WIDGET: usize = 0x0232_f110;
pub const WIDGET_RECT: usize = 0x0108_abf0;
pub const WIDGET_RECT_CODE: [u8; 14] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x40, 0x48, 0x89, 0xcf, 0x48, 0x8b, 0x49, 0x70];
pub const WIDGET_CHILDREN: usize = 0x02a2_95e0;
pub const WIDGET_CHILDREN_CODE: [u8; 13] = [0x48, 0x8b, 0x01, 0x48, 0x8b, 0x80, 0x30, 0x03, 0x00, 0x00, 0x48, 0xff, 0xe0];
pub const WIDGET_FOCUSABLE: usize = 0x00c8_0b90;
pub const WIDGET_FOCUSABLE_CODE: [u8; 15] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30, 0x48, 0x89, 0xce, 0xe8, 0x41, 0x00, 0x00, 0x00,
];
pub const NAV_WIDGET_FOCUSABLE: usize = 0x0232_f250;
pub const NAV_WIDGET_FOCUSABLE_CODE: [u8; 14] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d, 0x7c, 0x24, 0x24, 0x48, 0x89, 0xce];
/// The functor's copy function and empty function, as `0x232ed00` passes them.
pub const FUNCTOR_MANAGER: usize = 0x022e_66b0;
pub const FUNCTOR_MANAGER_CODE: [u8; 9] = [0x48, 0x85, 0xc9, 0x74, 0x10, 0x48, 0x8b, 0x42, 0x20];
pub const EMPTY_FUNCTION: usize = 0x0000_4380;
/// The title's "as widget" (`0x5359d40`: `vt[3](obj, &type)` with the widget
/// type id of `0x066a3d0`, `[0x146974ae8]`; the object or 0): the class test
/// the widget's own child walk (`0x5359cc0`) makes before reading
/// `+0x16c`/`+0x170`.
pub const AS_WIDGET: usize = 0x0535_9d40;
pub const AS_WIDGET_CODE: [u8; 25] = [
    0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d, 0x7c, 0x24, 0x24, 0x48, 0x89, 0xce, 0x48, 0x89, 0xf9, 0xe8, 0x7a, 0x06,
    0x31, 0xfb, 0x48, 0x8b, 0x06,
];
/// Sizes read as one block before an object is handed to the title: the
/// widget base class (its deleting destructor `0x22cc910` frees 0x1c0), the
/// navigation (0x1b8), the tab control (0x2d8), the smallest behaviour field
/// read through the list (`+0x41`, focusable).
pub const WIDGET_BYTES: u64 = 0x1c0;
pub const NAV_BYTES: u64 = 0x1b8;
pub const BEHAVIOUR_BYTES: u64 = 0x48;
/// More behaviours than this on one widget: not a behaviour list.
pub const MAX_BEHAVIOURS: u64 = 64;
/// Nav fields (see the module's notes).
pub const NAV_HOLDER: u64 = 0x30;
pub const NAV_ACTIVE: u64 = 0x3c;
pub const NAV_CHILDREN: u64 = 0x60;
pub const NAV_CHILD_COUNT: u64 = 0x68;
pub const NAV_PARENT: u64 = 0x70;
pub const NAV_FLAGS: u64 = 0x159;
pub const WIDGET_PARENT: u64 = 0x70;

pub const MAX_DEPTH: usize = 8;
pub const MAX_ITEMS: usize = 256;
pub static BASE: AtomicUsize = AtomicUsize::new(0);
pub fn ptr_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

///
/// # Safety
/// `base` is a mapped PE image (its headers are read).
pub unsafe fn image_size(base: usize) -> usize {
    // SAFETY: the headers of the image at `base`, the caller's promise.
    unsafe {
        // SAFETY: a mapped image keeps its headers.
        {
            let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
            ((nt + 0x50) as *const u32).read_unaligned() as usize
        }
    }
}

///
/// # Safety
/// `base` is a mapped PE image (its headers and `rva`'s bytes are read).
pub unsafe fn bytes_match(base: usize, rva: usize, expected: &[u8]) -> bool {
    // SAFETY: the image at `base`, the caller's promise; `rva..rva + expected.len()` is checked
    // inside its size first.
    unsafe {
        if rva.saturating_add(expected.len()) > image_size(base) {
            return false;
        }
        // SAFETY: inside the mapped image, whose headers gave its size.
        std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) == expected
    }
}

// ---------------------------------------------------------------------------
// The title's objects.
// ---------------------------------------------------------------------------

/// # Safety
/// `T` is plain data (integers, floats): every bit pattern valid.
///
/// # Safety
/// As `crate::memcheck::read`: `at..at + size_of::<T>()` is title memory (its
/// image, heaps or stacks) that no Rust value owns or borrows, of an object
/// alive for the call.
pub unsafe fn rd<T: crate::memcheck::Plain>(at: u64) -> T {
    // Every read of the title's memory is checked first: committed, readable,
    // not a guard page (a value that only looks like a pointer, such as
    // 0x400000000, gave an access violation in our code), and
    // copied by `crate::memcheck`'s watched copy (a page gone since the check
    // fails the read instead of faulting). An unreadable address reads as
    // zero (callers take 0 as "no").
    if (at >> 47) != 0 {
        UNREADABLE.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the plain integer / float types read here are valid as zero.
        return unsafe { std::mem::zeroed() };
    }
    // SAFETY: the caller's promise, forwarded.
    match unsafe { crate::memcheck::read::<T>(at as usize) } {
        Some(v) => v,
        None => {
            UNREADABLE.fetch_add(1, Ordering::Relaxed);
            // SAFETY: as above.
            unsafe { std::mem::zeroed() }
        }
    }
}

pub static UNREADABLE: AtomicU64 = AtomicU64::new(0);

/// `[at, at + len)` is committed, readable memory, no guard page
/// (`crate::memcheck`: the answers it keeps for 0.2 s, shared by every
/// thread; a mapped view asked again).
///
/// # Safety
/// As `crate::memcheck::readable`: the answer is advisory, `true` does not
/// keep the memory there; a caller reads the object only through [`rd`].
pub unsafe fn readable(at: u64, len: usize) -> bool {
    // SAFETY: every address here is the title objects this look found (the caller's promise) or
    // read out of it through the checked `rd`, on the UI's owner thread (the title's own call or
    // its per-frame update), and the title's functions at `base`, whose bytes matched at install.
    unsafe {
        if (at >> 47) != 0 {
            return false;
        }
        guarded_probe(at as usize, len)
    }
}

/// Advisory, as `crate::memcheck::readable`, but answered by two one-byte
/// guarded copies (its first and last byte): `crate::memcheck` keeps the
/// guarded reads' answers for the heap too (200 ms), while a raw
/// `crate::memcheck::readable` asks the kernel again for every heap object.
/// A walk of the UI tree makes thousands of these checks: raw, they cost
/// ~0.5 ms each in the title's big pools (a 13 s frame on the Terms screen).
///
/// # Safety
/// As [`readable`]: `at` is title memory no Rust value owns or borrows.
unsafe fn guarded_probe(at: usize, len: usize) -> bool {
    let Some(last) = at.checked_add(len.max(1) - 1) else {
        return false;
    };
    // SAFETY: one-byte guarded copies of the title's memory (the caller's
    // promise) into locals; a page gone fails the copy instead of faulting.
    unsafe { crate::memcheck::read::<u8>(at).is_some() && crate::memcheck::read::<u8>(last).is_some() }
}

/// The title image's ranges (absolute): the whole image, `.text`, `.rdata`.
#[derive(Clone, Copy, Debug)]
pub struct Sections {
    pub image: (u64, u64),
    pub text: (u64, u64),
    pub rdata: (u64, u64),
}

pub static SECTIONS: std::sync::OnceLock<Sections> = std::sync::OnceLock::new();

/// The image's `.text` and `.rdata` from its section headers.
///
/// # Safety
/// `base` is a mapped PE image (its section table is read).
pub unsafe fn sections_of(base: usize) -> Option<Sections> {
    // SAFETY: the headers and section table of the image at `base`, the caller's promise.
    unsafe {
        let size = image_size(base);
        // SAFETY: a mapped image keeps its headers; every read is bounds-checked
        // against the image size the headers gave.
        {
            let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
            let count = ((nt + 6) as *const u16).read_unaligned() as usize;
            let optional = ((nt + 0x14) as *const u16).read_unaligned() as usize;
            let first = nt + 0x18 + optional;
            let (mut text, mut rdata) = (None, None);
            for i in 0..count.min(96) {
                let s = first + i * 40;
                if s + 40 > base + size {
                    break;
                }
                let name = std::slice::from_raw_parts(s as *const u8, 8);
                let vsize = ((s + 8) as *const u32).read_unaligned() as u64;
                let va = ((s + 12) as *const u32).read_unaligned() as u64;
                if va + vsize > size as u64 {
                    continue;
                }
                let range = (base as u64 + va, base as u64 + va + vsize);
                if name == b".text\0\0\0" && text.is_none() {
                    text = Some(range);
                } else if name == b".rdata\0\0" && rdata.is_none() {
                    rdata = Some(range);
                }
            }
            Some(Sections {
                image: (base as u64, (base + size) as u64),
                text: text?,
                rdata: rdata?,
            })
        }
    }
}

pub fn inside(range: (u64, u64), at: u64, len: u64) -> bool {
    at >= range.0 && at.checked_add(len).is_some_and(|end| end <= range.1)
}

/// A heap object of the title: 8-aligned, outside the image, `[p, p + len)`
/// committed and readable (VirtualQuery). The crash of a test run (
/// `larp-image+0x230a693`) came from an "object" inside the image: a `.rdata`
/// vtable taken for a widget, whose `+0x78` (a slot: code at `0x52cac70`) went
/// to `0x0c80c30` as its behaviour list.
///
/// # Safety
/// `p` may be any address; the answer is advisory (see `crate::memcheck::readable`): a caller
/// that reads the object goes through [`rd`].
pub unsafe fn heap_object(s: &Sections, p: u64, len: u64) -> bool {
    // SAFETY: the one call is the advisory `readable` of `p`; nothing is read here.
    unsafe {
        ptr_ok(p) && p & 7 == 0 && !inside(s.image, p, 1) && readable(p, len as usize)
    }
}

/// The `IsA(this, &type_id)` shapes of the title (vtable slot 3), checked on
/// the 1.0.2.1 binary: every widget class (42 functions reaching
/// `0x2a2c600`, the widget's) and every behaviour class this module asks for
/// (`0x2329a00`, `0x232a690`, `0x232c610`, `0x2333100`, `0x2336410`,
/// `0x230af30`) is one of the two: read the class's type id with a getter,
/// compare, else ask the parent class (tail call). No other effect.
pub const ISA_SHAPE_A: [u8; 18] = [
    0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d, 0x7c, 0x24, 0x24, 0x48, 0x89, 0xd6, 0x48, 0x89, 0xf9, 0xe8,
];
pub const ISA_SHAPE_B: [u8; 22] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30, 0x48, 0x8d, 0x5c, 0x24, 0x2c, 0x48, 0x89, 0xce, 0x48, 0x89, 0xd7, 0x48, 0x89,
    0xd9, 0xe8,
];

///
/// # Safety
/// `at` is an address of the title image's `.text` (checked against `s`), read through
/// `crate::memcheck::read_bytes`.
pub unsafe fn code_is(s: &Sections, at: u64, expected: &[u8]) -> bool {
    // SAFETY: every address here is `at..at + expected.len()`, inside `.text` (checked first).
    unsafe {
        let mut got = vec![0u8; expected.len()];
        inside(s.text, at, expected.len() as u64) && crate::memcheck::read_bytes(at as usize, &mut got) && got == expected
    }
}

/// `f` has an IsA shape and its first call is a type-id getter
/// (`mov eax, [rip+x]; mov [rcx], eax; ret` or `mov dword [rcx], imm; ret`).
///
/// # Safety
/// `f` is an address of the title image's code (checked against `s`), read through
/// `crate::memcheck`.
pub unsafe fn isa_shaped(s: &Sections, f: u64) -> bool {
    // SAFETY: every address here is in the image's `.text` (each checked against `s` first): `f`,
    // its call's target and the getter.
    unsafe {
        let len = if code_is(s, f, &ISA_SHAPE_A) {
            ISA_SHAPE_A.len()
        } else if code_is(s, f, &ISA_SHAPE_B) {
            ISA_SHAPE_B.len()
        } else {
            return false;
        } as u64;
        let at = f + len;
        if !inside(s.text, at, 4) {
            return false;
        }
        let Some(rel) = crate::memcheck::read::<i32>(at as usize) else {
            return false;
        };
        let getter = (at + 4).wrapping_add(rel as i64 as u64);
        let mut g = [0u8; 9];
        if !inside(s.text, getter, 9) || !crate::memcheck::read_bytes(getter as usize, &mut g) {
            return false;
        }
        (g[0] == 0x8b && g[1] == 0x05 && g[6..9] == [0x89, 0x01, 0xc3]) || (g[0] == 0xc7 && g[1] == 0x01 && g[6] == 0xc3)
    }
}

/// What we know of a vtable: its slot 3 is a title IsA we may call; whether
/// its class is a widget (the title's own `0x5359d40`).
#[derive(Clone, Copy)]
pub struct ClassSeen {
    pub isa: bool,
    pub widget: Option<bool>,
}

thread_local! {
    /// Per vtable (static data of the image: the answers never change).
    static CLASSES: std::cell::RefCell<std::collections::HashMap<u64, ClassSeen>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

pub fn class_seen(vtable: u64) -> Option<ClassSeen> {
    CLASSES.with(|c| c.borrow().get(&vtable).copied())
}

pub fn class_note(vtable: u64, seen: ClassSeen) {
    CLASSES.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= 4096 {
            c.clear();
        }
        c.insert(vtable, seen);
    });
}

/// The vtable is in `.rdata`, readable through slot 3, and slot 3 is an IsA
/// of the title's shape (so calling it only answers a class question).
///
/// # Safety
/// `vtable` may be any address: it is checked to be in the image's `.rdata` before its slot 3
/// is read through `crate::memcheck::read`.
pub unsafe fn vtable_isa(s: &Sections, vtable: u64) -> bool {
    // SAFETY: the one read is slot 3 of `vtable`, once it is known to lie in `.rdata`.
    unsafe {
        if let Some(seen) = class_seen(vtable) {
            return seen.isa;
        }
        let ok = vtable & 7 == 0
            && inside(s.rdata, vtable, 0x20)
            && crate::memcheck::read::<u64>((vtable + 0x18) as usize).is_some_and(|f| isa_shaped(s, f));
        class_note(vtable, ClassSeen { isa: ok, widget: None });
        ok
    }
}

/// The title's IsA (slot 3) on an object whose vtable passed [`vtable_isa`].
///
/// # Safety
/// `obj` is a readable heap object whose vtable passed [`vtable_isa`].
pub unsafe fn title_isa(obj: u64, type_id: u32) -> bool {
    // SAFETY: every address here is `obj` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        type IsAFn = unsafe extern "C" fn(u64, *const u32) -> u8;
        // SAFETY: the caller's promise: slot 3 is an IsA of the title's shape.
        {
            let isa = rd::<u64>(rd::<u64>(obj) + 0x18) as usize;
            std::mem::transmute::<usize, IsAFn>(isa)(obj, &type_id) & 1 != 0
        }
    }
}

thread_local! {
    /// Per (vtable, type id): the IsA answer (static: a class's chain).
    static IS_A: std::cell::RefCell<std::collections::HashMap<(u64, u32), bool>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// `obj` is of the class `type_id` (or a subclass), by its own IsA (slot 3),
/// asked only of a heap object whose vtable passed [`vtable_isa`]; kept per
/// (vtable, type).
///
/// # Safety
/// `obj` is title memory (its image, heaps or stacks) that no Rust value owns or borrows, of an
/// object alive for the call, as `crate::memcheck::read` requires; it is read only through the
/// checked [`rd`].
pub unsafe fn class_is(obj: u64, type_id: u32, bytes: u64) -> bool {
    // SAFETY: every address here is `obj` (the caller's promise) or read out of it through the
    // checked `rd`.
    unsafe {
        let Some(s) = SECTIONS.get() else {
            return false;
        };
        if type_id == 0 || !heap_object(s, obj, bytes) {
            return false;
        }
        // SAFETY: a checked read.
        let vtable = rd::<u64>(obj);
        if !vtable_isa(s, vtable) {
            return false;
        }
        if let Some(&yes) = IS_A.with(|c| c.borrow().get(&(vtable, type_id)).copied()).as_ref() {
            return yes;
        }
        // SAFETY: a heap object whose slot 3 is an IsA of the title's shape.
        let yes = title_isa(obj, type_id);
        IS_A.with(|c| {
            let mut c = c.borrow_mut();
            if c.len() >= 4096 {
                c.clear();
            }
            c.insert((vtable, type_id), yes);
        });
        yes
    }
}

/// A type id of the title (its `.data` global, checked at install).
///
/// # Safety
/// `rva` is the RVA of a type id (an `u32` of the image's `.data`) of the image [`install`]
/// got.
pub unsafe fn type_id_at(rva: usize) -> u32 {
    // SAFETY: the one address here is `BASE + rva`, inside the mapped image (the caller's
    // promise).
    unsafe {
        let base = BASE.load(Ordering::Relaxed);
        if base == 0 {
            return 0;
        }
        // SAFETY: inside the mapped image (`.data`), checked at install.
        ((base + rva) as *const u32).read_unaligned()
    }
}

pub static NOT_WIDGET: AtomicU64 = AtomicU64::new(0);
pub static BAD_BEHAVIOURS: AtomicU64 = AtomicU64::new(0);

/// A title widget (`fwuiWidget` or a subclass), by the title's own class
/// test: `0x5359d40` (what the widget's child walk `0x5359cc0` runs before
/// reading `+0x16c`/`+0x170`) = `vt[3](obj, &type 0x66a3d0)`. It is called
/// only on a heap object (VirtualQuery) with a `.rdata` vtable whose slot 3
/// has the IsA shape; the answer is kept per vtable. Earlier, this only
/// checked that the first word pointed into the image, which any vtable in
/// `.rdata` also does.
///
/// # Safety
/// `w` is title memory (its image, heaps or stacks) that no Rust value owns or borrows, of an
/// object alive for the call, as `crate::memcheck::read` requires; it is read only through the
/// checked [`rd`].
pub unsafe fn is_widget(w: u64) -> bool {
    // SAFETY: every address here is `w` (the caller's promise) or read out of it through the
    // checked `rd`.
    unsafe {
        let Some(s) = SECTIONS.get() else {
            return false;
        };
        if !heap_object(s, w, WIDGET_BYTES) {
            return false;
        }
        // SAFETY: a checked read.
        let vtable = rd::<u64>(w);
        if !vtable_isa(s, vtable) {
            NOT_WIDGET.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        if let Some(widget) = class_seen(vtable).and_then(|c| c.widget) {
            return widget;
        }
        let base = BASE.load(Ordering::Relaxed);
        type AsWidgetFn = unsafe extern "C" fn(u64) -> u64;
        // SAFETY: bytes matched at install; a heap object whose slot 3 is an IsA.
        let widget = std::mem::transmute::<usize, AsWidgetFn>(base + AS_WIDGET)(w) == w;
        class_note(vtable, ClassSeen { isa: true, widget: Some(widget) });
        if !widget {
            NOT_WIDGET.fetch_add(1, Ordering::Relaxed);
        }
        widget
    }
}

/// The widget's behaviour list (`[w + 0x78]`, what `0x0c80c30` walks:
/// `{data, u16 count}`, `0x230a660`) read by us: on the heap, at most
/// [`MAX_BEHAVIOURS`] entries, each 0 or a heap object whose vtable's slot 3
/// is an IsA. `None`: not plausible (nothing of the title is called on it).
///
/// # Safety
/// `w` is title memory (its image, heaps or stacks) that no Rust value owns or borrows, of an
/// object alive for the call, as `crate::memcheck::read` requires; it is read only through the
/// checked [`rd`].
pub unsafe fn behaviour_list(s: &Sections, w: u64) -> Option<Vec<u64>> {
    // SAFETY: every address here is `w` (the caller's promise) or read out of it through the
    // checked `rd`.
    unsafe {
        // SAFETY: checked reads.
        {
            let list = rd::<u64>(w + 0x78);
            if list == 0 {
                return Some(Vec::new());
            }
            if !heap_object(s, list, 0x10) {
                return None;
            }
            let data = rd::<u64>(list);
            let count = u64::from(rd::<u16>(list + 8));
            if count == 0 {
                return Some(Vec::new());
            }
            if count > MAX_BEHAVIOURS || !heap_object(s, data, count * 8) {
                return None;
            }
            let mut out = Vec::with_capacity(count as usize);
            for i in 0..count {
                let b = rd::<u64>(data + i * 8);
                if b == 0 {
                    continue;
                }
                if !heap_object(s, b, BEHAVIOUR_BYTES) || !vtable_isa(s, rd::<u64>(b)) {
                    return None;
                }
                out.push(b);
            }
            Some(out)
        }
    }
}

/// A widget the title's functions may be handed: a widget by the class test
/// and with a plausible behaviour list (every call of ours that reaches
/// `0x0c80c30` inside the title: focusable tests, focus messages, hover).
///
/// # Safety
/// `w` is title memory (its image, heaps or stacks) that no Rust value owns or borrows, of an
/// object alive for the call, as `crate::memcheck::read` requires; it is read only through the
/// checked [`rd`].
pub unsafe fn widget_ok(w: u64) -> bool {
    // SAFETY: every address here is `w` (the caller's promise) or read out of it through the
    // checked `rd`.
    unsafe {
        let Some(s) = SECTIONS.get() else {
            return false;
        };
        if !is_widget(w) {
            return false;
        }
        if behaviour_list(s, w).is_none() {
            BAD_BEHAVIOURS.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        true
    }
}

/// A widget's children as the title's walk reads them (`0x5359cc0`: count
/// `+0x16c`, array `+0x170`, after the class test), at most `max`, the
/// array on the heap; only children that are widgets.
///
/// # Safety
/// `w` is title memory (its image, heaps or stacks) that no Rust value owns or borrows, of an
/// object alive for the call, as `crate::memcheck::read` requires; it is read only through the
/// checked [`rd`].
pub unsafe fn child_widgets(w: u64, max: u32) -> Vec<u64> {
    // SAFETY: every address here is `w` (the caller's promise) or read out of it through the
    // checked `rd`.
    unsafe {
        let Some(s) = SECTIONS.get() else {
            return Vec::new();
        };
        if !is_widget(w) {
            return Vec::new();
        }
        // SAFETY: checked reads of a widget.
        {
            let n = u64::from(rd::<u32>(w + 0x16c).min(max));
            let list = rd::<u64>(w + 0x170);
            if n == 0 || !heap_object(s, list, n * 8) {
                return Vec::new();
            }
            (0..n).map(|i| rd::<u64>(list + i * 8)).filter(|&c| is_widget(c)).collect()
        }
    }
}

/// A live `uiScreenNavigationBehavior` (a heap object of its size whose
/// vtable pointer is the class's).
///
/// # Safety
/// `nav` is title memory (its image, heaps or stacks) that no Rust value owns or borrows, of an
/// object alive for the call, as `crate::memcheck::read` requires; it is read only through the
/// checked [`rd`].
pub unsafe fn is_nav(base: usize, nav: u64) -> bool {
    // SAFETY: every address here is `nav` (the caller's promise) or read out of it through the
    // checked `rd`.
    unsafe {
        let Some(s) = SECTIONS.get() else {
            return false;
        };
        // SAFETY: checked first; a behaviour starts with its vtable.
        heap_object(s, nav, NAV_BYTES) && rd::<u64>(nav) == (base + NAV_VTABLE) as u64
    }
}

/// A behaviour of the class whose vtable is `vtable` (heap object, `bytes` readable).
///
/// # Safety
/// `b` is title memory (its image, heaps or stacks) that no Rust value owns or borrows, of an
/// object alive for the call, as `crate::memcheck::read` requires; it is read only through the
/// checked [`rd`].
pub unsafe fn is_behaviour(base: usize, b: u64, vtable: usize, bytes: u64) -> bool {
    // SAFETY: every address here is `b` (the caller's promise) or read out of it through the
    // checked `rd`.
    unsafe {
        let Some(s) = SECTIONS.get() else {
            return false;
        };
        // SAFETY: checked first.
        heap_object(s, b, bytes) && rd::<u64>(b) == (base + vtable) as u64
    }
}

///
/// # Safety
/// `nav` is title memory (its image, heaps or stacks) that no Rust value owns or borrows, of an
/// object alive for the call, as `crate::memcheck::read` requires; it is read only through the
/// checked [`rd`].
pub unsafe fn nav_widget(nav: u64) -> Option<u64> {
    // SAFETY: every address here is `nav` (the caller's promise) or read out of it through the
    // checked `rd`.
    unsafe {
        // SAFETY: a validated nav; its holder keeps the widget at `+0x10`.
        {
            let holder = rd::<u64>(nav + NAV_HOLDER);
            if !ptr_ok(holder) {
                return None;
            }
            let w = rd::<u64>(holder + 0x10);
            is_widget(w).then_some(w)
        }
    }
}

/// `fwuiWidget` visibility as `crate::mapmouse` reads it.
///
/// # Safety
/// `w` is title memory (its image, heaps or stacks) that no Rust value owns or borrows, of an
/// object alive for the call, as `crate::memcheck::read` requires; it is read only through the
/// checked [`rd`].
pub unsafe fn widget_visible(w: u64) -> bool {
    // SAFETY: every address here is `w` (the caller's promise) or read out of it through the
    // checked `rd`.
    unsafe {
        if !is_widget(w) {
            return false;
        }
        // SAFETY: a validated widget.
        rd::<u32>(w + 0x148) & 0x400 == 0
                && rd::<u8>(w + 0x153) == 1
                && rd::<u8>(w + 0x155) == 1
    }
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
pub struct Rect16(pub [f32; 4]);

/// The widget's rect `{x, y, w, h}` (`0x108abf0`).
///
/// # Safety
/// Inside a call of the title on that screen, a live widget, the call's bytes matched at install.
pub unsafe fn widget_rect(base: usize, w: u64) -> [f32; 4] {
    // SAFETY: every address here is `w` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        // Not a widget: an empty rect (`rect_ok` refuses it). `0x108abf0` climbs
        // the parents (`+0x70`), which the class test does not vouch for: those
        // stay the title's own pointers.
        if !is_widget(w) {
            return [f32::NAN; 4];
        }
        let mut r = Rect16::default();
        type RectFn = unsafe extern "C" fn(u64, *mut [f32; 4]);
        // SAFETY: the caller's promise.
        std::mem::transmute::<usize, RectFn>(base + WIDGET_RECT)(w, &mut r.0);
        r.0
    }
}

pub fn rect_ok(r: &[f32; 4]) -> bool {
    r.iter().all(|v| v.is_finite()) && r[2] > 0.0 && r[3] > 0.0
}

pub fn contains(r: &[f32; 4], p: [f32; 2]) -> bool {
    rect_ok(r) && p[0] >= r[0] && p[0] < r[0] + r[2] && p[1] >= r[1] && p[1] < r[1] + r[3]
}

pub fn centre(r: &[f32; 4]) -> [f32; 2] {
    [r[0] + 0.5 * r[2], r[1] + 0.5 * r[3]]
}

/// The functor `0x2a295e0` hands each child to (`{ctx, fn, manager, empty}`;
/// the manager copies 0x28 bytes).
#[repr(C, align(16))]
pub struct Functor {
    pub ctx: usize,
    pub call: usize,
    pub manager: usize,
    pub empty: usize,
    pub rest: [usize; 4],
}

pub struct Children {
    pub list: Vec<u64>,
}

pub unsafe extern "C" fn collect_child(ctx: *mut Children, child: u64) -> u32 {
    // SAFETY: `ctx` is the `Children` we hand the title's walk for this call; `child` is the child
    // widget it gives us.
    unsafe {
        // SAFETY: `ctx` is the `Children` of `widget_children`, alive for the call.
        let children = &mut *ctx;
        if ptr_ok(child) && children.list.len() < children.list.capacity() {
            children.list.push(child);
        }
        0
    }
}

/// The widget's children as the title walks them (`0x2a295e0`).
///
/// # Safety
/// Inside a call of the title on that screen, a live widget, the calls' bytes matched at install.
pub unsafe fn widget_children(base: usize, w: u64) -> Vec<u64> {
    // SAFETY: every address here is `w` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        if !is_widget(w) {
            return Vec::new();
        }
        let mut children = Children {
            list: Vec::with_capacity(MAX_ITEMS),
        };
        let functor = Functor {
            ctx: &mut children as *mut Children as usize,
            call: collect_child as *const () as usize,
            manager: base + FUNCTOR_MANAGER,
            empty: base + EMPTY_FUNCTION,
            rest: [0; 4],
        };
        type ChildrenFn = unsafe extern "C" fn(u64, *const Functor);
        // SAFETY: the caller's promise; the functor and its context outlive the call.
        std::mem::transmute::<usize, ChildrenFn>(base + WIDGET_CHILDREN)(w, &functor);
        children.list.into_iter().filter(|&c| is_widget(c)).collect()
    }
}

/// # Safety
/// Inside a call of the title on that screen, a live widget, the calls' bytes matched at install.
pub unsafe fn focusable(base: usize, w: u64, leaf: bool) -> bool {
    // SAFETY: every address here is `w` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        // Both tests walk the widget's behaviour list (`0x0c80c30`).
        if !widget_ok(w) {
            return false;
        }
        type TestFn = unsafe extern "C" fn(u64) -> u8;
        let at = if leaf { WIDGET_FOCUSABLE } else { NAV_WIDGET_FOCUSABLE };
        // SAFETY: the caller's promise.
        std::mem::transmute::<usize, TestFn>(base + at)(w) & 1 != 0
    }
}

/// # Safety
/// Inside a call of the title on that screen, a live nav, the call's bytes matched at install.
pub unsafe fn focused_widget(base: usize, nav: u64) -> u64 {
    // SAFETY: every address here is `nav` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        if !is_nav(base, nav) {
            return 0;
        }
        type FocusedFn = unsafe extern "C" fn(u64) -> u64;
        // SAFETY: the caller's promise.
        std::mem::transmute::<usize, FocusedFn>(base + FOCUSED_WIDGET)(nav)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub leaf: u64,
    pub widget: u64,
    pub index: usize,
    pub rect: [f32; 4],
}

/// The focusable items under `nav`, as `0x232ed00` would see them.
///
/// # Safety
/// Inside a call of the title on that screen, a live nav, the calls' bytes matched at install.
pub unsafe fn scan(base: usize, nav: u64, depth: usize, out: &mut Vec<Item>) {
    // SAFETY: every address here is `nav` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        if depth > MAX_DEPTH || out.len() >= MAX_ITEMS || !is_nav(base, nav) {
            return;
        }
        let Some(widget) = nav_widget(nav) else {
            return;
        };
        // SAFETY: a validated nav.
        let (count, flags) = (rd::<u16>(nav + NAV_CHILD_COUNT), rd::<u8>(nav + NAV_FLAGS));
        if flags & 4 == 0 && count != 0 {
            // SAFETY: the child list holds `count` pointers.
            let list = rd::<u64>(nav + NAV_CHILDREN);
            if !ptr_ok(list) {
                return;
            }
            for i in 0..u64::from(count.min(64)) {
                // SAFETY: inside the list.
                let child = rd::<u64>(list + i * 8);
                if !is_nav(base, child) {
                    continue;
                }
                let Some(child_widget) = nav_widget(child) else {
                    continue;
                };
                // SAFETY: the caller's promise.
                if focusable(base, child_widget, false) {
                    // SAFETY: as above.
                    scan(base, child, depth + 1, out);
                }
            }
            return;
        }
        // SAFETY: the caller's promise.
        let children = widget_children(base, widget);
        let mut index = 0;
        for child in children {
            if out.len() >= MAX_ITEMS {
                break;
            }
            // SAFETY: the caller's promise; the title's own test and rect.
            {
                if !focusable(base, child, count == 0) {
                    continue;
                }
                out.push(Item {
                    leaf: nav,
                    widget: child,
                    index,
                    rect: widget_rect(base, child),
                });
            }
            index += 1;
        }
    }
}

/// The top widget above `w` (through `+0x70`).
///
/// # Safety
/// `w` is title memory (its image, heaps or stacks) that no Rust value owns or borrows, of an
/// object alive for the call, as `crate::memcheck::read` requires; it is read only through the
/// checked [`rd`].
pub unsafe fn top_widget(w: u64) -> u64 {
    // SAFETY: every address here is `w` (the caller's promise) or read out of it through the
    // checked `rd`.
    unsafe {
        let mut top = w;
        for _ in 0..64 {
            // SAFETY: validated before each read.
            let parent = rd::<u64>(top + WIDGET_PARENT);
            if !is_widget(parent) {
                break;
            }
            top = parent;
        }
        top
    }
}

/// A root of the navigation tree on screen now, with its items.
pub struct Root {
    pub nav: u64,
    pub widget: u64,
    pub canvas: [f32; 4],
    pub focused: u64,
    pub items: Vec<Item>,
}

/// The root of the navigation tree `nav` is in (through `+0x70`).
///
/// # Safety
/// `nav` is title memory (its image, heaps or stacks) that no Rust value owns or borrows, of an
/// object alive for the call, as `crate::memcheck::read` requires; it is read only through the
/// checked [`rd`].
pub unsafe fn root_of(base: usize, nav: u64) -> Option<u64> {
    // SAFETY: every address here is `nav` (the caller's promise) or read out of it through the
    // checked `rd`.
    unsafe {
        let mut at = nav;
        for _ in 0..16 {
            if !is_nav(base, at) {
                return None;
            }
            // SAFETY: a validated nav.
            let parent = rd::<u64>(at + NAV_PARENT);
            if parent == 0 {
                return Some(at);
            }
            at = parent;
        }
        None
    }
}

/// The screen of the nav whose call we are in: its root, if that root is
/// on screen (active, widget visible). Only that screen is read or changed
/// from this call: the title runs its UI on several threads (the event
/// handler was seen on many), and a screen's own call is where its state is
/// the caller's.
///
/// # Safety
/// Inside a call of the title on `root`'s tree, the calls' bytes matched at install.
pub unsafe fn roots(base: usize, root: u64) -> Vec<Root> {
    // SAFETY: every address here is `root` (the caller's promise) or read out of it through the
    // checked `rd`, on the UI's owner thread (the title's own call or its per-frame update), and
    // the title's functions at `base`, whose bytes matched at install.
    unsafe {
        let mut out = Vec::new();
        if !is_nav(base, root) {
            return out;
        }
        // SAFETY: a validated nav.
        let (active, parent) = (rd::<u8>(root + NAV_ACTIVE), rd::<u64>(root + NAV_PARENT));
        if active != 1 || parent != 0 {
            return out;
        }
        let Some(widget) = nav_widget(root).filter(|&w| widget_visible(w)) else {
            return out;
        };
        let mut items = Vec::new();
        // SAFETY: the caller's promise.
        scan(base, root, 0, &mut items);
        let top = top_widget(widget);
        out.push(Root {
            nav: root,
            widget,
            // SAFETY: the caller's promise; the top widget was validated.
            canvas: widget_rect(base, top),
            // SAFETY: as above.
            focused: focused_widget(base, root),
            items,
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake image: `.text` (an IsA of shape A and its getter, garbage code)
    /// then `.rdata` (a vtable whose slot 3 is the IsA, one whose slot 3 is
    /// garbage), in one buffer; heap objects are separate allocations.
    struct Fake {
        image: Vec<u64>,
        s: Sections,
        isa: u64,
        junk: u64,
        vt_ok: u64,
        vt_junk: u64,
    }

    fn fake() -> Fake {
        let mut image = vec![0u64; 512];
        let start = image.as_mut_ptr() as u64;
        let bytes = unsafe { std::slice::from_raw_parts_mut(start as *mut u8, 512 * 8) };
        // .text = [0, 0x400): IsA at 0x10, its getter at 0x80, junk at 0x100.
        bytes[0x10..0x10 + ISA_SHAPE_A.len()].copy_from_slice(&ISA_SHAPE_A);
        let after_call = 0x10 + ISA_SHAPE_A.len() + 4;
        let rel = (0x80i32) - after_call as i32;
        bytes[0x10 + ISA_SHAPE_A.len()..after_call].copy_from_slice(&rel.to_le_bytes());
        bytes[0x80..0x89].copy_from_slice(&[0x8b, 0x05, 1, 2, 3, 4, 0x89, 0x01, 0xc3]);
        // The crash's slot-15 code: push rsi; push rdi; sub rsp,28; ...
        bytes[0x100..0x108].copy_from_slice(&[0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0xc5, 0xf8]);
        let s = Sections {
            image: (start, start + 512 * 8),
            text: (start, start + 0x400),
            rdata: (start + 0x400, start + 512 * 8),
        };
        // .rdata: vtable at 0x400 (slot 3 = IsA), vtable at 0x500 (slot 3 = junk).
        image[0x400 / 8 + 3] = start + 0x10;
        image[0x500 / 8 + 3] = start + 0x100;
        Fake {
            isa: start + 0x10,
            junk: start + 0x100,
            vt_ok: start + 0x400,
            vt_junk: start + 0x500,
            s,
            image,
        }
    }

    #[test]
    fn isa_shape_is_recognized_and_code_is_not() {
        // SAFETY: every address here is this test's own fake image or boxes (initialized, owned
        // here, not borrowed during the reads), or an address the checks refuse before any read.
        unsafe {
            let f = fake();
            assert!(isa_shaped(&f.s, f.isa));
            assert!(!isa_shaped(&f.s, f.junk));
            // Outside `.text` (in `.rdata`): never.
            assert!(!isa_shaped(&f.s, f.vt_ok));
            assert!(vtable_isa(&f.s, f.vt_ok));
            assert!(!vtable_isa(&f.s, f.vt_junk));
            // A "vtable" in `.text` (the crash: code taken for data).
            assert!(!vtable_isa(&f.s, f.isa & !7));
            let _ = &f.image;
        }
    }

    fn widget_with(list: u64) -> Box<[u64; 0x40]> {
        let mut w = Box::new([0u64; 0x40]);
        w[0x78 / 8] = list;
        w
    }

    #[test]
    fn behaviour_list_refuses_the_crash_shape() {
        // SAFETY: every address here is this test's own fake image or boxes (initialized, owned
        // here, not borrowed during the reads), or an address the checks refuse before any read.
        unsafe {
            let f = fake();
            // `+0x78` pointing into the image's code (the crash).
            let w = widget_with(f.junk);
            assert!(behaviour_list(&f.s, w.as_ptr() as u64).is_none());
            // No list: no behaviours, nothing to refuse.
            let w = widget_with(0);
            assert_eq!(behaviour_list(&f.s, w.as_ptr() as u64), Some(Vec::new()));
        }
    }

    #[test]
    fn behaviour_list_reads_a_plausible_list() {
        // SAFETY: every address here is this test's own fake image or boxes (initialized, owned
        // here, not borrowed during the reads), or an address the checks refuse before any read.
        unsafe {
            let f = fake();
            let mut b1 = Box::new([0u64; 16]);
            let mut b2 = Box::new([0u64; 16]);
            b1[0] = f.vt_ok;
            b2[0] = f.vt_ok;
            let data: Box<[u64; 3]> = Box::new([b1.as_ptr() as u64, 0, b2.as_ptr() as u64]);
            let list: Box<[u64; 2]> = Box::new([data.as_ptr() as u64, 3]);
            let w = widget_with(list.as_ptr() as u64);
            assert_eq!(behaviour_list(&f.s, w.as_ptr() as u64), Some(vec![b1.as_ptr() as u64, b2.as_ptr() as u64]));
            // An entry whose vtable's slot 3 is not an IsA: the whole list is refused.
            b2[0] = f.vt_junk;
            assert!(behaviour_list(&f.s, w.as_ptr() as u64).is_none());
            b2[0] = f.vt_ok;
            // An entry inside the image: refused.
            let data2: Box<[u64; 1]> = Box::new([f.vt_ok]);
            let list2: Box<[u64; 2]> = Box::new([data2.as_ptr() as u64, 1]);
            let w2 = widget_with(list2.as_ptr() as u64);
            assert!(behaviour_list(&f.s, w2.as_ptr() as u64).is_none());
            // A count no widget has: refused.
            let list3: Box<[u64; 2]> = Box::new([data.as_ptr() as u64, MAX_BEHAVIOURS + 1]);
            let w3 = widget_with(list3.as_ptr() as u64);
            assert!(behaviour_list(&f.s, w3.as_ptr() as u64).is_none());
        }
    }

    /// The probe answers as the raw check did: an object of ours is readable,
    /// an address with nothing mapped is not, a range that ends past the
    /// address space is not.
    #[test]
    fn readable_is_a_guarded_probe() {
        // SAFETY: this test's own box (initialized, owned here, not borrowed
        // during the reads), and addresses the probe refuses before any read.
        unsafe {
            let obj = Box::new([0u64; 8]);
            assert!(readable(obj.as_ptr() as u64, 64));
            assert!(!readable(0x10, 8));
            assert!(!readable(1 << 47, 8));
            assert!(!guarded_probe(usize::MAX - 2, 8));
        }
    }

    #[test]
    fn heap_object_refuses_image_and_unmapped() {
        // SAFETY: every address here is this test's own fake image or boxes (initialized, owned
        // here, not borrowed during the reads), or an address the checks refuse before any read.
        unsafe {
            let f = fake();
            let obj = Box::new([0u64; 8]);
            assert!(heap_object(&f.s, obj.as_ptr() as u64, 64));
            assert!(!heap_object(&f.s, f.vt_ok, 8));
            assert!(!heap_object(&f.s, obj.as_ptr() as u64 + 1, 8));
        }
    }
}
