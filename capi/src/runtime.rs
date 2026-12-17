use core::alloc::{GlobalAlloc, Layout};
#[cfg(feature = "std")]
use std::alloc::System;

/// Returns at least `size` writable bytes aligned to `align` (a power of two), or `NULL` on failure.
/// Live allocations must not overlap.
pub type MrsAllocFn = Option<unsafe extern "C" fn(size: usize, align: usize) -> *mut u8>;

/// Releases a live allocation with its original pointer, size and alignment.
pub type MrsFreeFn = Option<unsafe extern "C" fn(ptr: *mut u8, size: usize, align: usize)>;

/// Handles a panic without returning.
pub type MrsPanicFn = Option<unsafe extern "C" fn() -> !>;

static mut CALLBACKS: (MrsAllocFn, MrsFreeFn) = (None, None);

/// Installs the host allocator once in either build. Returns false for a missing callback or repeat call.
///
/// Without registration, `std` uses the system allocator. Allocating calls require registration without `std`.
///
/// # Safety
/// Register before any other library call, with no outstanding allocations. The caller must
/// serialize registration and synchronize it with all subsequent uses of this global allocator.
/// Both callbacks must honor their layout contracts, remain valid for the life of the process,
/// work on every calling thread and never unwind or reenter the library.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_set_allocator(alloc: MrsAllocFn, free: MrsFreeFn) -> bool {
    // SAFETY: The caller guarantees exclusive access during registration.
    if alloc.is_none() || free.is_none() || unsafe { CALLBACKS.0 }.is_some() {
        return false;
    }
    unsafe { CALLBACKS = (alloc, free) };
    true
}

struct HostAllocator;

#[global_allocator]
static HOST_ALLOCATOR: HostAllocator = HostAllocator;

// SAFETY: Registration precedes use and the callback pair cannot be replaced.
unsafe impl GlobalAlloc for HostAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: Registration is complete before any allocator use.
        if let Some(alloc) = unsafe { CALLBACKS.0 } {
            return unsafe { alloc(layout.size(), layout.align()) };
        }
        #[cfg(feature = "std")]
        unsafe {
            System.alloc(layout)
        }
        #[cfg(not(feature = "std"))]
        core::ptr::null_mut()
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: Without registration all blocks come from System, which can often grow them in place.
        #[cfg(feature = "std")]
        if unsafe { CALLBACKS.0 }.is_none() {
            return unsafe { System.realloc(block, layout, new_size) };
        }
        // SAFETY: The caller guarantees `new_size` is non-zero and valid for this alignment.
        let grown = unsafe { self.alloc(Layout::from_size_align_unchecked(new_size, layout.align())) };
        if !grown.is_null() {
            // SAFETY: Both blocks are live, distinct and at least this long; `block` is freed once.
            unsafe {
                core::ptr::copy_nonoverlapping(block, grown, layout.size().min(new_size));
                self.dealloc(block, layout);
            }
        }
        grown
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: The callback pair cannot change while allocations are live.
        let free = unsafe { CALLBACKS.1 };
        #[cfg(feature = "std")]
        if free.is_none() {
            // SAFETY: Without registration all blocks come from System.
            return unsafe { System.dealloc(block, layout) };
        }
        // SAFETY: System blocks returned above. A live host block implies both callbacks were installed.
        unsafe { free.unwrap_unchecked()(block, layout.size(), layout.align()) };
    }
}

#[cfg(not(feature = "std"))]
static mut PANIC_FN: MrsPanicFn = None;

/// Replaces the panic handler without `std`. Pass `NULL` to restore the default. Ignored with `std`.
///
/// # Safety
/// Without `std`, synchronize changes with all library calls and other handler changes.
/// Registered handlers must remain valid for the life of the process and never return, unwind
/// or reenter the library.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_set_panic_handler(handler: MrsPanicFn) {
    #[cfg(not(feature = "std"))]
    // SAFETY: The caller excludes concurrent handler reads and writes.
    unsafe {
        PANIC_FN = handler;
    }
    #[cfg(feature = "std")]
    let _ = handler;
}

#[cfg(not(feature = "std"))]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    // SAFETY: The caller synchronizes handler changes with library use.
    if let Some(handler) = unsafe { PANIC_FN } {
        unsafe { handler() }
    }

    #[cfg(target_os = "none")]
    loop {
        core::hint::spin_loop();
    }
    #[cfg(not(target_os = "none"))]
    {
        unsafe extern "C" {
            fn abort() -> !;
        }
        // SAFETY: C abort has no preconditions.
        unsafe { abort() }
    }
}

// Prebuilt core can reference this linker symbol even when panics abort.
/// cbindgen:ignore
#[cfg(all(not(feature = "std"), not(target_env = "msvc")))]
#[unsafe(no_mangle)]
const extern "C" fn rust_eh_personality() {}
