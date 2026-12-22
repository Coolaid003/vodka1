//! Thunks for the title's vtable slots, shared by the layer's UI hooks
//! (`crate::menupointer`, and the UI probe of `diagnostics` builds).
//!
//! A hook here points a slot of one of the title's vtables (in `.rdata`) at
//! a small thunk of ours that calls `callback(id, rcx)` and then jumps to the
//! title's function with the argument registers (`rcx`, `rdx`, `r8`, `r9`,
//! `xmm0..5`) and the stack it was called with (`rax`, `r10`, `r11` and the
//! flags, which carry no argument, are not kept). No CFG in build 1.0.2.1
//! (load config `GuardFlags` 0), so an indirect call may land on our page.
//!
//! Every slot taken is noted with the function it held, so that a second
//! hook on the same slot can still check the title's bytes ([`original_at`]).

use std::sync::Mutex;

/// The slots pointed at a thunk: (address of the slot, the title's function it held).
static HOOKED: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

/// Notes that the slot at `at` was pointed at a thunk and held `original`.
pub(crate) fn note(at: usize, original: usize) {
    let mut hooked = HOOKED.lock().unwrap_or_else(|e| e.into_inner());
    if !hooked.iter().any(|&(slot, _)| slot == at) {
        hooked.push((at, original));
    }
}

/// The title's function a vtable slot held before a hook of the layer
/// pointed it at a thunk (`None`: not a slot the layer took).
pub(crate) fn original_at(at: usize) -> Option<usize> {
    let hooked = HOOKED.lock().unwrap_or_else(|e| e.into_inner());
    hooked.iter().find(|&&(slot, _)| slot == at).map(|&(_, original)| original)
}

/// The thunk for one slot: calls `callback(id: u32, this: u64)` (C ABI),
/// then jumps to `original` with the caller's argument registers, `xmm0..5`
/// and stack.
pub(crate) fn thunk_with(id: u32, callback: usize, original: usize) -> Vec<u8> {
    let mut c = vec![0x51, 0x52, 0x41, 0x50, 0x41, 0x51]; // push rcx; push rdx; push r8; push r9
    c.extend([0x48, 0x81, 0xEC, 0x88, 0, 0, 0]); // sub rsp, 0x88 (16-byte aligned at the call)
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x7F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu [rsp+0x20+16x], xmmX
    }
    c.extend([0x48, 0x89, 0xCA]); // mov rdx, rcx (this)
    c.push(0xB9); // mov ecx, id
    c.extend(id.to_le_bytes());
    c.extend([0x48, 0xB8]); // mov rax, callback
    c.extend((callback as u64).to_le_bytes());
    c.extend([0xFF, 0xD0]); // call rax
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x6F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu xmmX, [rsp+..]
    }
    c.extend([0x48, 0x81, 0xC4, 0x88, 0, 0, 0]); // add rsp, 0x88
    c.extend([0x41, 0x59, 0x41, 0x58, 0x5A, 0x59]); // pop r9; pop r8; pop rdx; pop rcx
    c.extend([0xFF, 0x25, 0, 0, 0, 0]); // jmp [rip]
    c.extend((original as u64).to_le_bytes());
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thunk_ends_with_a_jump_to_the_original() {
        let code = thunk_with(7, 0x1122_3344_5566_7788, 0x0102_0304_0506_0708);
        let n = code.len();
        assert_eq!(&code[n - 14..n - 8], &[0xFF, 0x25, 0, 0, 0, 0]);
        assert_eq!(&code[n - 8..], &0x0102_0304_0506_0708u64.to_le_bytes());
        // `mov ecx, id` right before the callback's address.
        let at = code.windows(5).position(|w| w == [0xB9, 7, 0, 0, 0]).expect("mov ecx, id");
        assert_eq!(&code[at + 5..at + 7], &[0x48, 0xB8]);
        assert_eq!(&code[at + 7..at + 15], &0x1122_3344_5566_7788u64.to_le_bytes());
    }

    #[test]
    fn a_slot_keeps_the_first_original_noted() {
        note(0x7000_0010, 0x1000);
        note(0x7000_0010, 0x2000);
        assert_eq!(original_at(0x7000_0010), Some(0x1000));
        assert_eq!(original_at(0x7000_0018), None);
    }
}
