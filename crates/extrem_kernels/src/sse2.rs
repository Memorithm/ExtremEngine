//! Inline assembly under the x86-64 System V Rust caller. No calls, no stack access.
use super::Line;

#[inline]
pub(super) fn transport(old: &Line, supply: &Line, loss: &Line) -> Line {
    let mut dst = Line::default();
    // SAFETY: four live 64-byte aligned objects, immutable sources, distinct exclusive
    // output. Aligned accesses are at 0/16/32/48. Unaligned neighbours start at
    // 2,14,18,30,34,46 and never cross byte 63. SSE2 is a compile-time condition.
    // No implicit integer scratch registers. XMM clobbers are declared to LLVM.
    unsafe {
        core::arch::asm!(
            "movdqa xmm0, [{src} + 0]",
            "movdqa xmm1, xmm0",
            "psrlw xmm1, 6",
            "psubw xmm0, xmm1",
            "psubw xmm0, xmm1",
            "movdqa xmm2, xmm1",
            "pslldq xmm2, 2",
            "movdqu xmm1, [{src} + 2]",
            "psrlw xmm1, 6",
            "paddw xmm0, xmm2",
            "paddw xmm0, xmm1",
            "paddusw xmm0, [{add} + 0]",
            "psubusw xmm0, [{sub} + 0]",
            "movdqa [{outp} + 0], xmm0",
            "movdqa xmm0, [{src} + 16]",
            "movdqa xmm1, xmm0",
            "psrlw xmm1, 6",
            "psubw xmm0, xmm1",
            "psubw xmm0, xmm1",
            "movdqu xmm2, [{src} + 14]",
            "psrlw xmm2, 6",
            "movdqu xmm1, [{src} + 18]",
            "psrlw xmm1, 6",
            "paddw xmm0, xmm2",
            "paddw xmm0, xmm1",
            "paddusw xmm0, [{add} + 16]",
            "psubusw xmm0, [{sub} + 16]",
            "movdqa [{outp} + 16], xmm0",
            "movdqa xmm0, [{src} + 32]",
            "movdqa xmm1, xmm0",
            "psrlw xmm1, 6",
            "psubw xmm0, xmm1",
            "psubw xmm0, xmm1",
            "movdqu xmm2, [{src} + 30]",
            "psrlw xmm2, 6",
            "movdqu xmm1, [{src} + 34]",
            "psrlw xmm1, 6",
            "paddw xmm0, xmm2",
            "paddw xmm0, xmm1",
            "paddusw xmm0, [{add} + 32]",
            "psubusw xmm0, [{sub} + 32]",
            "movdqa [{outp} + 32], xmm0",
            "movdqa xmm0, [{src} + 48]",
            "movdqa xmm1, xmm0",
            "psrlw xmm1, 6",
            "psubw xmm0, xmm1",
            "psubw xmm0, xmm1",
            "movdqu xmm2, [{src} + 46]",
            "psrlw xmm2, 6",
            "psrldq xmm1, 2",
            "paddw xmm0, xmm2",
            "paddw xmm0, xmm1",
            "paddusw xmm0, [{add} + 48]",
            "psubusw xmm0, [{sub} + 48]",
            "movdqa [{outp} + 48], xmm0",
            src=in(reg) old.0.as_ptr(),
            add=in(reg) supply.0.as_ptr(),
            sub=in(reg) loss.0.as_ptr(),
            outp=in(reg) dst.0.as_mut_ptr(),
            out("xmm0") _,out("xmm1") _,out("xmm2") _,
            options(nostack,preserves_flags),
        );
    }
    dst
}
