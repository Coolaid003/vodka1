//! Native code in place of the immediate forms of SSE4a's `extrq` and
//! `insertq`, on a host without SSE4a.
//!
//! The exception itself proves the bytes at `Rip` are such an instruction, so
//! nothing is scanned for: a site is replaced when it first faults, after it
//! was emulated. Its first five bytes become a jump to code of its own, which
//! does the same work and jumps back. The immediate forms are six bytes or
//! longer; the register forms can be four and stay emulated.
//!
//! Another thread may be running the same code, so the five bytes change in
//! one atomic store. That needs them inside one aligned 16-byte block, as they
//! are at twelve addresses of sixteen. Any other site stays emulated.

use std::sync::atomic::{
    AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};

use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use super::{Field, Op, REPLACING, field_mask};

/// The code of one site: a 16-byte mask, then the instructions.
const SLOT: usize = 80;
const CODE: usize = 16;
/// Room for 3,276 sites in an image.
const AREA: usize = 256 << 10;
const JUMP: usize = 5;

/// Where an image's code goes. `start` is written last.
struct Area {
    start: AtomicUsize,
    image: AtomicUsize,
    image_end: AtomicUsize,
    used: AtomicUsize,
}

/// The title's executable and the DLLs it ships. An image past these stays
/// emulated.
static AREAS: [Area; 16] = [const {
    Area {
        start: AtomicUsize::new(0),
        image: AtomicUsize::new(0),
        image_end: AtomicUsize::new(0),
        used: AtomicUsize::new(0),
    }
}; 16];
static NEXT_AREA: AtomicUsize = AtomicUsize::new(0);

/// CPUID leaf `0x8000_0001`, ECX bit 6.
fn host_has_sse4a() -> bool {
    use std::arch::x86_64::__cpuid;
    __cpuid(0x8000_0000).eax >= 0x8000_0001 && __cpuid(0x8000_0001).ecx & 1 << 6 != 0
}

/// `LARP_PATCH_INSERTQ=1` (or `on`): off by default until it has been
/// measured in the title on a host without SSE4a.
fn enabled(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on"))
}

/// Makes room near the image just mapped at `base` for its sites' code, so
/// that nothing is allocated while an exception is handled.
pub(crate) fn prepare(base: usize, size: usize) -> anyhow::Result<()> {
    if !enabled(std::env::var("LARP_PATCH_INSERTQ").ok().as_deref())
        || host_has_sse4a()
        || !is_x86_feature_detected!("cmpxchg16b")
    {
        return Ok(());
    }
    tracing::info!("insertq/extrq: native code after their first fault (LARP_PATCH_INSERTQ)");
    make_room(base, size)
}

fn make_room(base: usize, size: usize) -> anyhow::Result<()> {
    let Some(area) = AREAS.get(NEXT_AREA.fetch_add(1, Relaxed)) else {
        return Ok(());
    };
    let block = crate::tls::near_block(base, size, AREA)?;
    let mut old = 0;
    // SAFETY: the whole of a block just allocated.
    unsafe {
        std::ptr::write_bytes(block, 0xcc, AREA);
        if VirtualProtect(block.cast(), AREA, PAGE_EXECUTE_READ, &mut old) == 0 {
            anyhow::bail!("VirtualProtect(insertq code) failed: {}", std::io::Error::last_os_error());
        }
    }
    area.image.store(base, Relaxed);
    area.image_end.store(base + size, Relaxed);
    area.start.store(block as usize, Release);
    Ok(())
}

impl Area {
    /// The start of its code, if it is the area of the image that holds `at`.
    fn of(&self, at: usize) -> Option<usize> {
        let start = self.start.load(Acquire);
        (start != 0 && (self.image.load(Relaxed)..self.image_end.load(Relaxed)).contains(&at)).then_some(start)
    }
}

/// Whether `bytes`, at `rip`, are a jump [`replace`] wrote: the thread faulted
/// on the instruction before another one replaced it, and resumes there.
pub(super) fn replaced(bytes: &[u8], rip: u64) -> bool {
    let Some(&[0xe9, a, b, c, d]) = bytes.first_chunk::<JUMP>() else {
        return false;
    };
    let rel = i64::from(i32::from_le_bytes([a, b, c, d]));
    let target = (rip + JUMP as u64).wrapping_add_signed(rel) as usize;
    AREAS.iter().filter_map(|area| area.of(rip as usize)).any(|start| {
        (start..start + AREA).contains(&target) && (target - start) % SLOT == CODE
    })
}

/// `prefix [REX] 0F op modrm` between two XMM registers.
fn sse(out: &mut Vec<u8>, prefix: u8, op: u8, reg: usize, rm: usize) {
    let (reg, rm) = (reg as u8, rm as u8);
    out.push(prefix);
    let rex = 0x40 | (reg >> 3) << 2 | (rm >> 3);
    if rex != 0x40 {
        out.push(rex);
    }
    out.extend_from_slice(&[0x0f, op, 0xc0 | (reg & 7) << 3 | (rm & 7)]);
}

/// `66 [REX] 0F 73 /group count`: a shift of both quadwords.
fn shift(out: &mut Vec<u8>, group: u8, reg: usize, count: u8) {
    out.push(0x66);
    if reg >= 8 {
        out.push(0x41);
    }
    out.extend_from_slice(&[0x0f, 0x73, 0xc0 | group << 3 | (reg as u8 & 7), count]);
}

/// `pand reg, [the slot's mask]`; `out` holds the slot's code before it.
fn and_mask(out: &mut Vec<u8>, reg: usize) {
    out.push(0x66);
    if reg >= 8 {
        out.push(0x44);
    }
    out.extend_from_slice(&[0x0f, 0xdb, 0x05 | (reg as u8 & 7) << 3]);
    let disp = -((CODE + out.len() + 4) as i32);
    out.extend_from_slice(&disp.to_le_bytes());
}

/// The slot for `op` at `slot`, going on at `next`. It leaves the state the
/// emulation leaves: the result in the low quadword of `dst`, zero in the high
/// one, and every other register, the flags and MXCSR as they were. None for
/// an instruction this does not replace, or a `next` out of reach.
fn build(op: Op, slot: usize, next: usize) -> Option<Vec<u8>> {
    let mut code = Vec::with_capacity(SLOT);
    let mask = match op {
        Op::Extrq { dst, field: Field::Immediate { len, index } } => {
            shift(&mut code, 2, dst, index & 63); // psrlq
            and_mask(&mut code, dst);
            field_mask(len)
        }
        Op::Insertq { dst, src, field: Field::Immediate { len, index } } => {
            // One register beside the two, kept on the stack. RSP moves
            // first, as Windows may overwrite what is below it; `lea` keeps
            // the flags.
            let spare = (0..3).find(|r| *r != dst && *r != src)?;
            let modrm = 0x04 | (spare as u8) << 3;
            code.extend_from_slice(&[0x48, 0x8d, 0x64, 0x24, 0xf0]); // lea rsp, [rsp-16]
            code.extend_from_slice(&[0x0f, 0x11, modrm, 0x24]); // movups [rsp], spare
            // dst ^ ((dst ^ src << index) & mask)
            sse(&mut code, 0x66, 0x6f, spare, src); // movdqa
            shift(&mut code, 6, spare, index & 63); // psllq
            sse(&mut code, 0x66, 0xef, spare, dst); // pxor
            and_mask(&mut code, spare);
            sse(&mut code, 0x66, 0xef, dst, spare); // pxor
            sse(&mut code, 0xf3, 0x7e, dst, dst); // movq, zeroing the high quadword
            code.extend_from_slice(&[0x0f, 0x10, modrm, 0x24]); // movups spare, [rsp]
            code.extend_from_slice(&[0x48, 0x8d, 0x64, 0x24, 0x10]); // lea rsp, [rsp+16]
            field_mask(len) << (index & 63)
        }
        _ => return None,
    };
    let from = slot + CODE + code.len() + JUMP;
    let rel = i32::try_from(next as i64 - from as i64).ok()?;
    code.push(0xe9);
    code.extend_from_slice(&rel.to_le_bytes());
    let mut out = Vec::with_capacity(SLOT);
    out.extend_from_slice(&u128::from(mask).to_le_bytes());
    out.append(&mut code);
    debug_assert!(out.len() <= SLOT);
    Some(out)
}

/// Replaces the instruction `op` at `at`, `next` the address after it, for the
/// executions to come. One thread replaces at a time; one that finds another
/// at it, or cannot replace, leaves the instruction as it is.
///
/// # Safety
/// `op` is what the bytes from `at` to `next`, code of the process, decode to.
pub(super) unsafe fn replace(op: Op, at: u64, next: u64) -> bool {
    let (at, next) = (at as usize, next as usize);
    let within = at % 16;
    if next.wrapping_sub(at) < JUMP || within + JUMP > 16 {
        return false;
    }
    let Some((area, start)) = AREAS.iter().find_map(|area| Some((area, area.of(at)?))) else {
        return false;
    };
    if REPLACING.swap(true, Acquire) {
        return false;
    }
    // SAFETY: forwarded from the caller; this thread holds `REPLACING`.
    let done = unsafe { replace_in(area, start, op, at, next) }.is_some();
    REPLACING.store(false, Release);
    done
}

/// # Safety
/// As [`replace`], with `REPLACING` held and the jump inside one block.
unsafe fn replace_in(area: &Area, start: usize, op: Op, at: usize, next: usize) -> Option<()> {
    // Another thread that faulted here may have been first.
    // SAFETY: code of the process.
    if unsafe { (at as *const u8).read_volatile() } == 0xe9 {
        return None;
    }
    let index = area.used.load(Relaxed);
    if (index + 1) * SLOT > AREA {
        return None;
    }
    let slot = start + index * SLOT;
    let code = build(op, slot, next)?;
    let rel = i32::try_from((slot + CODE) as i64 - (at + JUMP) as i64).ok()?;
    let within = at % 16;
    let mut jump = [0u8; 16];
    jump[within] = 0xe9;
    jump[within + 1..within + JUMP].copy_from_slice(&rel.to_le_bytes());
    let mut mask = [0u8; 16];
    mask[within..within + JUMP].fill(0xff);
    // SAFETY: a free slot of the area, then the block that holds the site.
    // Both stay executable while they are writable.
    unsafe {
        writable(slot, code.len(), || {
            std::ptr::copy_nonoverlapping(code.as_ptr(), slot as *mut u8, code.len());
        })?;
        area.used.store(index + 1, Relaxed);
        writable(at - within, 16, || {
            store((at - within) as *mut u128, u128::from_le_bytes(mask), u128::from_le_bytes(jump));
        })
    }
}

/// Runs `write` with the `len` bytes at `at` writable, then gives them back
/// the protection they had. None, with nothing written, if Windows refuses.
///
/// # Safety
/// `len` bytes at `at` are code of the process, and `write` writes only there.
unsafe fn writable(at: usize, len: usize, write: impl FnOnce()) -> Option<()> {
    let mut old = 0;
    // SAFETY: forwarded from the caller.
    unsafe {
        if VirtualProtect(at as *const _, len, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return None;
        }
        write();
        VirtualProtect(at as *const _, len, old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as *const _, len);
    }
    Some(())
}

/// Sets the bytes of `mask` in the block at `block` to those of `value`, in
/// one store.
///
/// # Safety
/// `block` is aligned and writable, and the processor has `cmpxchg16b`.
#[target_feature(enable = "cmpxchg16b")]
unsafe fn store(block: *mut u128, mask: u128, value: u128) {
    use std::sync::atomic::Ordering::SeqCst;
    // SAFETY: forwarded from the caller. A torn first read only costs a turn.
    unsafe {
        let mut seen = block.read_volatile();
        loop {
            let found = std::arch::x86_64::cmpxchg16b(block, seen, (seen & !mask) | value, SeqCst, SeqCst);
            if found == seen {
                break;
            }
            seen = found;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::arch::asm;
    use std::sync::atomic::AtomicBool;

    use iced_x86::{Decoder, DecoderOptions, FlowControl};
    use windows_sys::Win32::System::Diagnostics::Debug::CONTEXT;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, VirtualAlloc};

    use super::*;
    use crate::console_insn::{classify, emulate, extrq, insertq};

    /// What `fxsave64` writes: MXCSR at 24, the XMM registers from 160.
    #[repr(C, align(16))]
    struct State([u8; 512]);

    impl State {
        fn new() -> Self {
            let mut state = State([0; 512]);
            // SAFETY: 512 aligned bytes.
            unsafe { asm!("fxsave64 [{}]", in(reg) state.0.as_mut_ptr()) };
            for (i, byte) in state.0[160..416].iter_mut().enumerate() {
                *byte = (i as u8).wrapping_mul(73) ^ 0xa5;
            }
            state
        }

        fn low(&self, reg: usize) -> u64 {
            u64::from_le_bytes(self.0[160 + 16 * reg..][..8].try_into().unwrap())
        }

        fn set(&mut self, reg: usize, low: u64) {
            self.0[160 + 16 * reg..][..16].copy_from_slice(&u128::from(low).to_le_bytes());
        }

        /// MXCSR and the XMM registers.
        fn kept(&self) -> (&[u8], &[u8]) {
            (&self.0[24..28], &self.0[160..416])
        }
    }

    /// Pages standing in for an image, with room for its sites' code.
    struct Code {
        base: usize,
        end: usize,
    }

    impl Code {
        const SIZE: usize = 1 << 20;

        fn new() -> Self {
            // SAFETY: a fresh allocation, kept for the life of the process as
            // the area made for it is.
            let base = unsafe {
                VirtualAlloc(std::ptr::null(), Self::SIZE, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE)
            } as usize;
            assert_ne!(base, 0);
            make_room(base, Self::SIZE).unwrap();
            Code { base, end: base }
        }

        /// A function around `site`, and the site's address, `offset` into a
        /// 16-byte block. It loads the state at RCX, sets CF, runs the site,
        /// saves the state to RDX and returns the flags.
        fn around(&mut self, site: &[u8], offset: usize) -> (usize, usize) {
            let head = [0x48, 0x0f, 0xae, 0x09, 0x31, 0xc0, 0xf9]; // fxrstor64 [rcx]; xor eax, eax; stc
            let tail = [0x48, 0x0f, 0xae, 0x02, 0x9c, 0x58, 0xc3]; // fxsave64 [rdx]; pushfq; pop rax; ret
            let at = (self.end + head.len()).next_multiple_of(16) + offset;
            let entry = at - head.len();
            self.end = at + site.len() + tail.len();
            assert!(self.end <= self.base + Self::SIZE);
            // SAFETY: inside this allocation, past every function before.
            unsafe {
                for (to, bytes) in [(entry, &head[..]), (at, site), (at + site.len(), &tail[..])] {
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), to as *mut u8, bytes.len());
                }
            }
            (entry, at)
        }
    }

    fn run(entry: usize, state: &State) -> (State, u64) {
        let mut out = State([0; 512]);
        let flags;
        // SAFETY: a function of `Code::around`. It changes every XMM register.
        unsafe {
            asm!(
                "call {}", in(reg) entry, in("rcx") state.0.as_ptr(), in("rdx") out.0.as_mut_ptr(), out("rax") flags,
                out("xmm0") _, out("xmm1") _, out("xmm2") _, out("xmm3") _, out("xmm4") _, out("xmm5") _,
                out("xmm6") _, out("xmm7") _, out("xmm8") _, out("xmm9") _, out("xmm10") _, out("xmm11") _,
                out("xmm12") _, out("xmm13") _, out("xmm14") _, out("xmm15") _,
            );
        }
        (out, flags)
    }

    fn insertq_bytes(dst: usize, src: usize, len: u8, index: u8) -> Vec<u8> {
        let mut out = Vec::new();
        sse(&mut out, 0xf2, 0x78, dst, src);
        out.extend_from_slice(&[len, index]);
        out
    }

    fn extrq_bytes(dst: usize, len: u8, index: u8) -> Vec<u8> {
        let mut out = Vec::new();
        sse(&mut out, 0x66, 0x78, 0, dst);
        out.extend_from_slice(&[len, index]);
        out
    }

    fn replace_at(at: usize, bytes: &[u8]) -> bool {
        let decoded = classify(bytes, at as u64);
        assert_eq!(decoded.next, (at + bytes.len()) as u64);
        // SAFETY: the site was just written from these bytes.
        unsafe { replace(decoded.op.unwrap(), at as u64, decoded.next) }
    }

    /// Other tests share the one-at-a-time flag.
    fn replace_soon(at: usize, bytes: &[u8]) {
        while !replace_at(at, bytes) {
            std::thread::yield_now();
        }
    }

    /// Runs the replacement and checks the whole register state against the
    /// emulation's arithmetic and, where the host has SSE4a, the instruction.
    fn check(code: &mut Code, bytes: &[u8], dst: usize, expected: impl Fn(&State) -> u64) {
        let (entry, at) = code.around(bytes, 0);
        let mut state = State::new();
        let value = expected(&state);
        let native = host_has_sse4a().then(|| run(entry, &state));
        replace_soon(at, bytes);
        let (got, flags) = run(entry, &state);
        state.set(dst, value);
        assert!(got.kept() == state.kept(), "{bytes:02x?}");
        if let Some((mut native, native_flags)) = native {
            assert_eq!(native.low(dst), value, "{bytes:02x?} on the processor");
            assert_eq!(flags & 0xcd5, native_flags & 0xcd5);
            // The processor leaves the high quadword undefined.
            native.set(dst, value);
            assert!(got.kept() == native.kept(), "{bytes:02x?} on the processor");
        }
    }

    #[test]
    fn every_defined_field_matches_the_emulation_and_the_processor() {
        let mut code = Code::new();
        // A field past bit 63 is undefined on the processor. Length 0 is 64.
        for index in 0..64u8 {
            for len in (1..=64 - index).step_by(if index % 8 == 0 { 1 } else { 5 }) {
                let len = len & 63;
                check(&mut code, &insertq_bytes(4, 11, len, index), 4, |s| insertq(s.low(4), s.low(11), len, index));
                check(&mut code, &extrq_bytes(9, len, index), 9, |s| extrq(s.low(9), len, index));
            }
        }
    }

    #[test]
    fn every_register_pair_keeps_the_others() {
        let mut code = Code::new();
        for dst in 0..16 {
            check(&mut code, &extrq_bytes(dst, 17, 23), dst, |s| extrq(s.low(dst), 17, 23));
            for src in 0..16 {
                check(&mut code, &insertq_bytes(dst, src, 17, 23), dst, |s| insertq(s.low(dst), s.low(src), 17, 23));
            }
        }
    }

    #[test]
    fn the_switch_is_off_unless_asked_for() {
        assert!([None, Some(""), Some("0"), Some("off"), Some("yes?")].iter().all(|v| !enabled(*v)));
        assert!([Some("1"), Some(" 1 "), Some("On")].iter().all(|v| enabled(*v)));
    }

    #[test]
    fn slots_hold_whole_code_that_returns_after_the_site() {
        for (dst, src) in [(0, 1), (15, 14), (8, 8), (2, 0)] {
            let field = Field::Immediate { len: 8, index: 8 };
            for op in [Op::Insertq { dst, src, field }, Op::Extrq { dst, field }] {
                let slot = 0x7ff6_0000_0000;
                let bytes = build(op, slot, slot - 0x1234).unwrap();
                assert!(bytes.len() <= SLOT);
                let mut decoder = Decoder::with_ip(64, &bytes[CODE..], (slot + CODE) as u64, DecoderOptions::NONE);
                let mut last = decoder.decode();
                while decoder.can_decode() {
                    assert_eq!(last.flow_control(), FlowControl::Next);
                    assert_eq!(last.rflags_modified(), 0);
                    if last.is_ip_rel_memory_operand() {
                        assert_eq!(last.ip_rel_memory_address(), slot as u64);
                    }
                    last = decoder.decode();
                }
                assert_eq!(last.near_branch_target(), (slot - 0x1234) as u64);
                assert!(build(op, slot, slot + (1 << 32)).is_none());
            }
            let register = Op::Insertq { dst, src, field: Field::Register(src) };
            assert!(build(register, 0x1_0000, 0x2_0000).is_none());
        }
    }

    #[test]
    fn a_fault_replaces_the_site_and_a_late_one_resumes_at_it() {
        let mut code = Code::new();
        let bytes = insertq_bytes(1, 2, 8, 16);
        let (entry, at) = code.around(&bytes, 11);
        // SAFETY: plain data.
        let mut ctx: CONTEXT = unsafe { std::mem::zeroed() };
        // Another test may hold the one-at-a-time flag: then the next fault
        // replaces it.
        // SAFETY: the union's register view, and a context at the site.
        unsafe {
            while (at as *const u8).read_volatile() != 0xe9 {
                ctx.Rip = at as u64;
                ctx.Anonymous.FltSave.XmmRegisters[1].Low = 0;
                ctx.Anonymous.FltSave.XmmRegisters[2].Low = 0xab;
                assert_eq!(emulate(&mut ctx), -1);
                assert_eq!(ctx.Rip, (at + bytes.len()) as u64);
                assert_eq!(ctx.Anonymous.FltSave.XmmRegisters[1].Low, 0xab_0000);
            }
            // A thread that faulted before the store finds the jump.
            ctx.Rip = at as u64;
            ctx.Anonymous.FltSave.XmmRegisters[1].Low = 7;
            assert_eq!(emulate(&mut ctx), -1);
            assert_eq!(ctx.Rip, at as u64);
            assert_eq!(ctx.Anonymous.FltSave.XmmRegisters[1].Low, 7);
        }
        let state = State::new();
        assert_eq!(run(entry, &state).0.low(1), insertq(state.low(1), state.low(2), 8, 16));
        // The title's own jumps are not taken for one.
        assert!(!replaced(&[0xe9, 0, 0, 0, 0], at as u64));
    }

    #[test]
    fn a_site_across_two_blocks_or_in_another_image_stays() {
        let mut code = Code::new();
        let bytes = insertq_bytes(1, 2, 8, 16);
        for offset in 12..16 {
            let (_, at) = code.around(&bytes, offset);
            assert!(!replace_at(at, &bytes));
            // SAFETY: the site.
            assert_eq!(unsafe { std::slice::from_raw_parts(at as *const u8, bytes.len()) }, bytes);
        }
        #[repr(align(16))]
        struct Elsewhere([u8; 6]);
        let elsewhere = Elsewhere(bytes.clone().try_into().unwrap());
        assert!(!replace_at(elsewhere.0.as_ptr() as usize, &bytes));
        assert_eq!(elsewhere.0[..], bytes);
    }

    /// The store lands under threads running the site. Needs the instruction.
    #[test]
    fn threads_running_a_site_see_it_whole_while_it_is_replaced() {
        if !host_has_sse4a() {
            return;
        }
        let mut code = Code::new();
        let bytes = insertq_bytes(3, 12, 12, 20);
        for round in 0..600 {
            let (entry, at) = code.around(&bytes, round % 12);
            let stop = AtomicBool::new(false);
            let started = AtomicUsize::new(0);
            std::thread::scope(|scope| {
                for _ in 0..3 {
                    scope.spawn(|| {
                        let state = State::new();
                        let want = insertq(state.low(3), state.low(12), 12, 20);
                        started.fetch_add(1, Relaxed);
                        loop {
                            let last = stop.load(Relaxed);
                            for _ in 0..50 {
                                assert_eq!(run(entry, &state).0.low(3), want);
                            }
                            if last {
                                break;
                            }
                        }
                    });
                }
                while started.load(Relaxed) < 3 {
                    std::hint::spin_loop();
                }
                replace_soon(at, &bytes);
                stop.store(true, Relaxed);
            });
        }
    }
}
