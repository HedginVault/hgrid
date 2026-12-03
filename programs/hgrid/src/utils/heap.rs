//! Global allocator that bumps **upward** from the heap start, up to 256 KiB.
//!
//! Solana's default allocator bumps down from the end of a fixed 32 KiB heap, which runs out
//! after about six Flight-proxied orders in one `place_orders` (each CPI allocates and nothing is
//! freed). Growing upward keeps every instruction that fits in 32 KiB working without a heap
//! request; a relayer sending more orders per call adds ComputeBudget `RequestHeapFrame`
//! (up to 256 KiB). Enabled by the `custom-heap` feature (default), which turns the default
//! allocator off.
#[cfg(all(target_os = "solana", feature = "custom-heap"))]
mod allocator {
    use core::{
        alloc::{GlobalAlloc, Layout},
        mem::size_of,
        ptr::null_mut,
    };

    const HEAP_START: usize = 0x300000000;
    const HEAP_MAX: usize = 256 * 1024;

    struct UpwardBump;

    unsafe impl GlobalAlloc for UpwardBump {
        #[inline]
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let next = HEAP_START as *mut usize;
            let mut pos = *next;
            if pos == 0 {
                pos = HEAP_START + size_of::<usize>();
            }
            let start = (pos + layout.align() - 1) & !(layout.align() - 1);
            let end = match start.checked_add(layout.size()) {
                Some(end) if end <= HEAP_START + HEAP_MAX => end,
                _ => return null_mut(),
            };
            *next = end;
            start as *mut u8
        }

        #[inline]
        unsafe fn dealloc(&self, _: *mut u8, _: Layout) {}
    }

    #[global_allocator]
    static ALLOCATOR: UpwardBump = UpwardBump;
}
