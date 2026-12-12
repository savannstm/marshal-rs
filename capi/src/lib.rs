#![cfg_attr(not(feature = "std"), no_std)]
// The `extern "C"` rules are in the crate docs below, not repeated per function.
#![allow(clippy::missing_safety_doc)]
#![allow(clippy::too_long_first_doc_paragraph)]
// Lengths come from `u32` fields or are checked against `i32::MAX`, so truncating casts are safe.
#![allow(clippy::cast_possible_truncation, clippy::option_if_let_else)]
//! C bindings for `marshal-rs`. Pointers handed out borrow the arena and stay valid until `mrs_arena_free`.
//! An arena may be read from several threads at once while none of them changes it. Out-parameters may be
//! `NULL`. Running out of memory aborts the process.

extern crate alloc;
extern crate marshal_rs_core as marshal_rs;

use alloc::{boxed::Box, string::String, sync::Arc, vec::Vec};
use core::slice;
use marshal_rs::{Arena, Kind, ReadError, RubyVersion, ValueId, ValueRef};

/// The value `id` names - or, if `id` is not a node of the arena (a stale or foreign id), makes the
/// calling function return `$none` instead of indexing out of bounds.
macro_rules! val {
    ($arena:expr, $id:expr, $none:expr) => {{
        let arena: &MrsArena = $arena;
        if !arena.0.contains($id) {
            return $none;
        }
        ValueRef::new(&arena.0, $id)
    }};
}

/// An index into an `MrsArena`. `MRS_VALUE_ID_NONE` means "no value". A foreign or stale id is harmless:
/// `mrs_kind` returns `MRS_KIND_INVALID`.
pub type MrsValueId = u32;

/// See [`MrsValueId`].
pub const MRS_VALUE_ID_NONE: MrsValueId = u32::MAX;

// `marshal_rs::ValueId` is a plain `u32`, so the C type can be spelled as one.
const _: fn(ValueId) -> MrsValueId = |id| id;

/// `mrs_encoding_id` of `ASCII-8BIT`, Ruby's default encoding.
pub const MRS_ENCODING_ASCII_8BIT: u8 = 0;

/// `mrs_encoding_id` of an encoding whose name isn't in the fixed table; resolve it with
/// `mrs_encoding_name` instead of hardcoding against the id.
pub const MRS_ENCODING_CUSTOM: u8 = 255;

/// `mrs_encoding_id` of `US-ASCII`.
pub const MRS_ENCODING_US_ASCII: u8 = 66;

/// `mrs_encoding_id` of `UTF-8`.
pub const MRS_ENCODING_UTF_8: u8 = 74;

/// `mrs_as_regexp` / `mrs_push_regexp` option bit: case-insensitive (`/i`).
pub const MRS_REGEXP_IGNORE_CASE: u8 = 1;

/// `mrs_as_regexp` / `mrs_push_regexp` option bit: extended (`/x`).
pub const MRS_REGEXP_EXTENDED: u8 = 2;

/// `mrs_as_regexp` / `mrs_push_regexp` option bit: multiline (`/m`).
pub const MRS_REGEXP_MULTILINE: u8 = 4;

// The C constants are spelled as literals for cbindgen, which can't see into the core crate.
const _: () = {
    assert!(MRS_ENCODING_ASCII_8BIT == marshal_rs::ENCODING_ASCII_8BIT);
    assert!(MRS_ENCODING_US_ASCII == marshal_rs::ENCODING_US_ASCII);
    assert!(MRS_ENCODING_UTF_8 == marshal_rs::ENCODING_UTF_8);
    assert!(MRS_ENCODING_CUSTOM == marshal_rs::ENCODING_CUSTOM);
    assert!(MRS_REGEXP_IGNORE_CASE == marshal_rs::wire::REGEXP_IGNORE_CASE);
    assert!(MRS_REGEXP_EXTENDED == marshal_rs::wire::REGEXP_EXTENDED);
    assert!(MRS_REGEXP_MULTILINE == marshal_rs::wire::REGEXP_MULTILINE);
};

/// Returns at least `size` writable bytes aligned to `align` (a power of two), or `NULL` on failure.
/// Live allocations must not overlap.
pub type MrsAllocFn = extern "C" fn(size: usize, align: usize) -> *mut u8;

/// Releases a live allocation with its original pointer, size and alignment. Returns nothing.
pub type MrsFreeFn = extern "C" fn(ptr: *mut u8, size: usize, align: usize);

/// Replaces the library's panic behavior. Never returns.
pub type MrsPanicFn = extern "C" fn() -> !;

/// Registers the host's panic handler. Built without `std`, panics call it instead of trapping; with `std`,
/// this has no effect. Optional. Call it before any other library call.
///
/// # Safety
/// The handler must stay valid for the life of the process, must never return or unwind, and must not
/// reenter the library.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_set_panic_handler(handler: MrsPanicFn) {
    #[cfg(not(feature = "std"))]
    host_alloc::set_panic(handler);
    #[cfg(feature = "std")]
    let _ = handler;
}

/// Registers the host's allocator. Required before any other `mrs_*` call in a `no_std` build; a no-op with `std`.
///
/// # Safety
///
/// `alloc`/`free` must stay valid for the life of the process, be callable from any thread that uses this
/// library, and `free` must receive exactly the `(ptr, size, align)` that `alloc` returned.
/// Neither callback may unwind or reenter the library.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_set_allocator(alloc: MrsAllocFn, free: MrsFreeFn) {
    #[cfg(not(feature = "std"))]
    host_alloc::set(alloc, free);
    #[cfg(feature = "std")]
    let _ = (alloc, free);
}

#[cfg(not(feature = "std"))]
mod host_alloc {
    use super::{MrsAllocFn, MrsFreeFn, MrsPanicFn};
    use core::{
        alloc::{GlobalAlloc, Layout},
        hint::spin_loop,
        ptr,
        sync::atomic::{AtomicU8, AtomicUsize, Ordering},
    };

    const UNSET: u8 = 0;
    const SETTING: u8 = 1;
    const READY: u8 = 2;

    static STATE: AtomicU8 = AtomicU8::new(UNSET);
    static ALLOC_FN: AtomicUsize = AtomicUsize::new(0);
    static FREE_FN: AtomicUsize = AtomicUsize::new(0);

    /// Only the first call takes effect: switching allocators once memory is outstanding would free
    /// it through the wrong one.
    pub fn set(alloc: MrsAllocFn, free: MrsFreeFn) {
        if STATE
            .compare_exchange(UNSET, SETTING, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            ALLOC_FN.store(alloc as usize, Ordering::Relaxed);
            FREE_FN.store(free as usize, Ordering::Relaxed);
            STATE.store(READY, Ordering::Release);
        } else {
            while STATE.load(Ordering::Acquire) == SETTING {
                spin_loop();
            }
        }
    }

    static PANIC_FN: AtomicUsize = AtomicUsize::new(0);

    pub fn set_panic(handler: MrsPanicFn) {
        PANIC_FN.store(handler as usize, Ordering::Release);
    }

    struct HostAlloc;

    unsafe impl GlobalAlloc for HostAlloc {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if STATE.load(Ordering::Acquire) != READY {
                return ptr::null_mut();
            }
            // SAFETY: `STATE == READY` happens-after `set` stored a `MrsAllocFn` in `ALLOC_FN`.
            let alloc: MrsAllocFn = unsafe { core::mem::transmute(ALLOC_FN.load(Ordering::Relaxed)) };
            alloc(layout.size(), layout.align())
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            if STATE.load(Ordering::Acquire) != READY {
                return;
            }
            // SAFETY: `STATE == READY` happens-after `set` stored a `MrsFreeFn` in `FREE_FN`.
            let free: MrsFreeFn = unsafe { core::mem::transmute(FREE_FN.load(Ordering::Relaxed)) };
            free(ptr, layout.size(), layout.align());
        }
    }

    #[global_allocator]
    static HOST_ALLOC: HostAlloc = HostAlloc;

    #[panic_handler]
    fn panic(_info: &core::panic::PanicInfo) -> ! {
        let handler = PANIC_FN.load(Ordering::Acquire);
        if handler != 0 {
            // SAFETY: the only nonzero value stored is a `MrsPanicFn` cast by the setter.
            let handler: MrsPanicFn = unsafe { core::mem::transmute(handler) };
            // The host guarantees the handler never returns or unwinds.
            handler()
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
            // SAFETY: C `abort` has no preconditions.
            unsafe { abort() }
        }
    }

    // Prebuilt sysroot `core`/`alloc` carry `.eh_frame` references to `rust_eh_personality` even under
    // `panic = "abort"`; panics abort above, so this stub only satisfies the linker on `no_std` builds.
    /// cbindgen:ignore
    #[cfg(not(target_env = "msvc"))]
    #[unsafe(no_mangle)]
    extern "C" fn rust_eh_personality() {}
}

/// The single copy of the input that loaded arenas borrow their strings from (instead of one heap block per
/// string); shared by the arenas of one `mrs_load_many`.
struct InputCopy(*mut [u8]);

// SAFETY: the bytes are never written after `new`, and `drop` runs once, on whichever thread held the last `Arc`.
unsafe impl Send for InputCopy {}
// SAFETY: as above; shared access only reads.
unsafe impl Sync for InputCopy {}

impl InputCopy {
    fn new(bytes: &[u8]) -> Arc<Self> {
        Arc::new(Self(Box::into_raw(Box::<[u8]>::from(bytes))))
    }

    /// The copy, for an arena to borrow. It is valid for as long as this `InputCopy` lives, which
    /// [`MrsArena`] guarantees by dropping its arena first.
    fn bytes(&self) -> &'static [u8] {
        // SAFETY: the pointer came from a `Box` that is only freed in `drop`, and nothing writes to it.
        unsafe { &*self.0 }
    }
}

impl Drop for InputCopy {
    fn drop(&mut self) {
        // SAFETY: made by `Box::into_raw` in `new`, freed here once.
        drop(unsafe { Box::from_raw(self.0) });
    }
}

/// Opaque owning handle to a loaded or built `Arena`. Must be released exactly once via
/// `mrs_arena_free`.
///
/// The fields drop in order, so the arena (which borrows from the input copy) is gone before the copy is.
#[allow(dead_code)] // the second field is held for its Drop: the arena borrows from it
pub struct MrsArena(Arena<'static>, Arc<InputCopy>);

// C may hand each arena of a list to its own thread, so what they share has to be thread-safe.
const _: () = {
    const fn thread_safe<T: Send + Sync>() {}
    thread_safe::<MrsArena>();
};

impl MrsArena {
    fn built(arena: Arena<'static>) -> Self {
        Self(arena, InputCopy::new(&[]))
    }
}

/// Mirrors (a subset of) `ReadError` as a stable, C-representable code.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MrsError {
    Ok = 0,
    UnexpectedEof = 1,
    InvalidHeader = 2,
    InvalidTag = 3,
    SymbolTableFull = 4,
    UnknownSymbolLink = 5,
    UnknownObjectLink = 6,
    LengthOverflow = 7,
    Unsupported = 8,
    TrailingData = 9,
    EmptyName = 10,
    NegativeLength = 11,
}

/// Mirrors `marshal_rs::Kind`, in declaration order.
///
/// Spelled out here (rather than exporting `Kind` itself) so the C ABI doesn't silently change when
/// the core crate grows a variant: the exhaustive `From<Kind>` below stops compiling instead.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MrsKind {
    Nil = 0,
    True = 1,
    False = 2,
    Fixnum = 3,
    Bignum = 4,
    Float = 5,
    /// Raw bytes with no declared text encoding, implicitly `ASCII-8BIT`.
    Bytes = 6,
    /// Text that carried a declared encoding; see `mrs_encoding_id`.
    Str = 7,
    Symbol = 8,
    Regexp = 9,
    Array = 10,
    Hash = 11,
    Struct = 12,
    Object = 13,
    Class = 14,
    Module = 15,
    /// Returned by `mrs_kind` for an id that is not a node of the arena.
    Invalid = 255,
}

impl From<Kind> for MrsKind {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Nil => Self::Nil,
            Kind::True => Self::True,
            Kind::False => Self::False,
            Kind::Fixnum => Self::Fixnum,
            Kind::Bignum => Self::Bignum,
            Kind::Float => Self::Float,
            Kind::Bytes => Self::Bytes,
            Kind::Str => Self::Str,
            Kind::Symbol => Self::Symbol,
            Kind::Regexp => Self::Regexp,
            Kind::Array => Self::Array,
            Kind::Hash => Self::Hash,
            Kind::Struct => Self::Struct,
            Kind::Object => Self::Object,
            Kind::Class => Self::Class,
            Kind::Module => Self::Module,
        }
    }
}

impl From<ReadError> for MrsError {
    fn from(err: ReadError) -> Self {
        match err {
            ReadError::UnexpectedEof { .. } => Self::UnexpectedEof,
            ReadError::InvalidHeader => Self::InvalidHeader,
            ReadError::InvalidTag { .. } => Self::InvalidTag,
            ReadError::SymbolTableFull => Self::SymbolTableFull,
            ReadError::UnknownSymbolLink { .. } => Self::UnknownSymbolLink,
            ReadError::UnknownObjectLink { .. } => Self::UnknownObjectLink,
            ReadError::LengthOverflow => Self::LengthOverflow,
            ReadError::NegativeLength { .. } => Self::NegativeLength,
            ReadError::Unsupported(_) => Self::Unsupported,
            ReadError::TrailingData { .. } => Self::TrailingData,
            ReadError::EmptyName { .. } => Self::EmptyName,
        }
    }
}

/// A Ruby whose conventions a load or a build follows, passed as a `uint32_t`. Values are only ever appended.
///
/// 2.7 stands for 2.7.8, and 3.3 and later for the latest patch release of that branch.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MrsRubyVersion {
    V1_8_1 = 0,
    V1_8_7 = 1,
    V1_9_2 = 2,
    V1_9_3 = 3,
    V2_7 = 4,
    V3_3 = 5,
    V3_4 = 6,
    V4_0 = 7,
}

/// The version `value` names, if it is an `MrsRubyVersion`.
const fn version_arg(value: u32) -> Option<RubyVersion> {
    const VERSIONS: [(MrsRubyVersion, RubyVersion); 8] = [
        (MrsRubyVersion::V1_8_1, RubyVersion::V1_8_1),
        (MrsRubyVersion::V1_8_7, RubyVersion::V1_8_7),
        (MrsRubyVersion::V1_9_2, RubyVersion::V1_9_2),
        (MrsRubyVersion::V1_9_3, RubyVersion::V1_9_3),
        (MrsRubyVersion::V2_7, RubyVersion::V2_7),
        (MrsRubyVersion::V3_3, RubyVersion::V3_3),
        (MrsRubyVersion::V3_4, RubyVersion::V3_4),
        (MrsRubyVersion::V4_0, RubyVersion::V4_0),
    ];
    let mut at = 0;
    while at < VERSIONS.len() {
        if VERSIONS[at].0 as u32 == value {
            return Some(VERSIONS[at].1);
        }
        at += 1;
    }
    None
}

/// The error for a number that is no `MrsRubyVersion`.
const UNKNOWN_VERSION: ReadError = ReadError::Unsupported("unknown Ruby version");

/// Where and why a load failed; see `mrs_load_ex`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MrsLoadError {
    pub code: MrsError,
    /// Byte offset into the failing stream for `UnexpectedEof`, `InvalidTag`, `TrailingData`, `EmptyName` and
    /// `NegativeLength`, else `0`.
    pub offset: usize,
}

impl From<ReadError> for MrsLoadError {
    fn from(err: ReadError) -> Self {
        let offset = match err {
            ReadError::UnexpectedEof { offset }
            | ReadError::InvalidTag { offset, .. }
            | ReadError::TrailingData { offset }
            | ReadError::EmptyName { offset }
            | ReadError::NegativeLength { offset, .. } => offset,
            _ => 0,
        };
        Self {
            code: err.into(),
            offset,
        }
    }
}

const NO_ERROR: MrsLoadError = MrsLoadError {
    code: MrsError::Ok,
    offset: 0,
};

/// Writes `value` to the C out-parameter `out`, unless it is `NULL` (a caller that only wants to know whether
/// the value is of that kind passes `NULL`). A raw pointer, not a reference: C hands over uninitialized
/// memory, which a Rust reference may not point to.
unsafe fn put<T>(out: *mut T, value: T) {
    if !out.is_null() {
        unsafe { out.write(value) };
    }
}

/// Builds a byte slice from a C `(pointer, length)`. `from_raw_parts` needs a non-null pointer even for
/// an empty slice, and C callers pass `NULL, 0`.
const unsafe fn bytes_arg<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(ptr, len) }
    }
}

/// Loads a Marshal byte stream into a new `MrsArena`, or returns `NULL` and, if `out_error` is not
/// `NULL`, writes the reason there.
///
/// # Safety
///
/// `buf` must point to `len` readable bytes (it may be `NULL` if `len` is `0`). `out_error` must be
/// `NULL` or point to a writable `MrsError`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_load(buf: *const u8, len: usize, out_error: *mut MrsError) -> *mut MrsArena {
    let mut detail = NO_ERROR;
    // SAFETY: The caller supplies the input slice and detail is writable.
    let arena = unsafe { mrs_load_ex(buf, len, &raw mut detail) };
    if !out_error.is_null() {
        unsafe { *out_error = detail.code };
    }
    arena
}

/// `mrs_load`, reporting the error offset too.
///
/// # Safety
///
/// As `mrs_load`, with `out_error` `NULL` or pointing to a writable `MrsLoadError`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_load_ex(buf: *const u8, len: usize, out_error: *mut MrsLoadError) -> *mut MrsArena {
    unsafe { load_one(buf, len, out_error, marshal_rs::load) }
}

/// `mrs_load_ex`, reading the stream as the Ruby `version` (an `MrsRubyVersion`) does: what it refuses is an error
/// (`Unsupported`), and what every Ruby accepts but `mrs_load` does not is accepted, bytes after the value
/// included. The arena remembers the version, which its builder functions then follow. `NULL` with `Unsupported`
/// for an unknown version.
///
/// # Safety
///
/// As `mrs_load_ex`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_load_as(
    buf: *const u8,
    len: usize,
    version: u32,
    out_error: *mut MrsLoadError,
) -> *mut MrsArena {
    let load = |bytes| version_arg(version).map_or(Err(UNKNOWN_VERSION), |version| marshal_rs::load_as(bytes, version));
    unsafe { load_one(buf, len, out_error, load) }
}

unsafe fn load_one(
    buf: *const u8,
    len: usize,
    out_error: *mut MrsLoadError,
    load: impl FnOnce(&'static [u8]) -> Result<Arena<'static>, ReadError>,
) -> *mut MrsArena {
    let input = InputCopy::new(unsafe { bytes_arg(buf, len) });
    let result = load(input.bytes());
    let (arena, detail) = match result {
        Ok(arena) => (Box::into_raw(Box::new(MrsArena(arena, input))), NO_ERROR),
        Err(err) => (core::ptr::null_mut(), err.into()),
    };
    if !out_error.is_null() {
        unsafe { *out_error = detail };
    }
    arena
}

/// The arenas `mrs_load_many` loaded, taken out one at a time.
pub struct MrsArenaList(Vec<Option<MrsArena>>);

/// Loads every Marshal stream concatenated in `buf` (an RPG Maker save file is several).
///
/// Returns `NULL` and writes the reason to `out_error` (if not `NULL`; its offset is within the failing stream).
///
/// # Safety
///
/// As `mrs_load_ex`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_load_many(buf: *const u8, len: usize, out_error: *mut MrsLoadError) -> *mut MrsArenaList {
    unsafe { load_list(buf, len, out_error, marshal_rs::load_many) }
}

/// `mrs_load_many`, reading each stream as `mrs_load_as` does.
///
/// # Safety
///
/// As `mrs_load_ex`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_load_many_as(
    buf: *const u8,
    len: usize,
    version: u32,
    out_error: *mut MrsLoadError,
) -> *mut MrsArenaList {
    let load =
        |bytes| version_arg(version).map_or(Err(UNKNOWN_VERSION), |version| marshal_rs::load_many_as(bytes, version));
    unsafe { load_list(buf, len, out_error, load) }
}

unsafe fn load_list(
    buf: *const u8,
    len: usize,
    out_error: *mut MrsLoadError,
    load: impl FnOnce(&'static [u8]) -> Result<Vec<Arena<'static>>, ReadError>,
) -> *mut MrsArenaList {
    let input = InputCopy::new(unsafe { bytes_arg(buf, len) });
    let result = load(input.bytes());
    let (list, detail) = match result {
        Ok(arenas) => {
            let arenas = arenas
                .into_iter()
                .map(|arena| Some(MrsArena(arena, Arc::clone(&input))));
            (Box::into_raw(Box::new(MrsArenaList(arenas.collect()))), NO_ERROR)
        }
        Err(err) => (core::ptr::null_mut(), err.into()),
    };
    if !out_error.is_null() {
        unsafe { *out_error = detail };
    }
    list
}

/// How many arenas the list holds.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_arena_list_len(list: &MrsArenaList) -> usize {
    list.0.len()
}

/// Takes arena `index` out of the list; it is then yours to release with `mrs_arena_free`. `NULL` if
/// `index` is out of range or the arena was already taken.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_arena_list_take(list: &mut MrsArenaList, index: usize) -> *mut MrsArena {
    list.0
        .get_mut(index)
        .and_then(Option::take)
        .map_or(core::ptr::null_mut(), |arena| Box::into_raw(Box::new(arena)))
}

/// Releases a list and every arena still in it. `NULL` is a no-op.
///
/// # Safety
///
/// `list` must come from `mrs_load_many` and not be freed already.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_arena_list_free(list: *mut MrsArenaList) {
    if !list.is_null() {
        drop(unsafe { Box::from_raw(list) });
    }
}

/// Releases an `MrsArena` handle. `NULL` is a no-op.
///
/// # Safety
///
/// `arena` must be a handle previously returned by `mrs_load` (or built via this module)
/// and not already freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_arena_free(arena: *mut MrsArena) {
    if !arena.is_null() {
        drop(unsafe { Box::from_raw(arena) });
    }
}

/// Dumps `arena` back to Marshal bytes into a freshly heap-allocated buffer; `*out_len` receives
/// its length. Free the result with `mrs_buffer_free`. Returns `NULL` if `out_len` is `NULL`, since a buffer
/// cannot be freed without its length.
///
/// # Safety
///
/// `arena` must be a valid handle. `out_len` must be `NULL` or point to a writable `usize`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_dump(arena: *const MrsArena, out_len: *mut usize) -> *mut u8 {
    if out_len.is_null() {
        return core::ptr::null_mut();
    }
    let arena = unsafe { &(*arena).0 };
    let (ptr, len) = leak_bytes(marshal_rs::dump(arena));
    unsafe { out_len.write(len) };
    ptr
}

/// Hands `bytes` to C as `(ptr, len)`, released by `mrs_buffer_free(ptr, len)`.
///
/// Goes through a boxed slice, the one conversion guaranteeing capacity == length, which `mrs_buffer_free`
/// relies on to rebuild the allocation with the layout it was made with.
fn leak_bytes(bytes: Vec<u8>) -> (*mut u8, usize) {
    let boxed = bytes.into_boxed_slice();
    let len = boxed.len();
    (Box::into_raw(boxed).cast::<u8>(), len)
}

/// Releases a buffer returned by `mrs_dump` or `mrs_as_bignum_decimal`. `len` must be the length that came with
/// it. A `NULL` `buf` is ignored.
///
/// # Safety
///
/// `buf` must be `NULL`, or `buf`/`len` must be exactly the pointer/length pair returned together by a single
/// such call, not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_buffer_free(buf: *mut u8, len: usize) {
    if !buf.is_null() {
        drop(unsafe { Box::from_raw(core::ptr::slice_from_raw_parts_mut(buf, len)) });
    }
}

/// The id of the arena's root value.
#[unsafe(no_mangle)]
pub const extern "C" fn mrs_root(arena: &MrsArena) -> MrsValueId {
    arena.0.root()
}

/// The kind of the value `id`.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_kind(arena: &MrsArena, id: MrsValueId) -> MrsKind {
    val!(arena, id, MrsKind::Invalid).kind().into()
}

/// Writes the value to `*out` and returns `true` if it is a `true`/`false`, else returns `false`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_as_bool(arena: &MrsArena, id: MrsValueId, out: *mut bool) -> bool {
    match val!(arena, id, false).as_bool() {
        Some(v) => {
            // SAFETY: Each output is null or writable under the C API contract.
            unsafe {
                put(out, v);
            }
            true
        }
        None => false,
    }
}

/// Writes the value to `*out` and returns `true` if it is a fixnum (or a bignum that fits), else
/// returns `false`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_as_i64(arena: &MrsArena, id: MrsValueId, out: *mut i64) -> bool {
    match val!(arena, id, false).as_i64() {
        Some(v) => {
            // SAFETY: Each output is null or writable under the C API contract.
            unsafe {
                put(out, v);
            }
            true
        }
        None => false,
    }
}

/// Writes the value to `*out` and returns `true` if it is a float, else returns `false`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_as_f64(arena: &MrsArena, id: MrsValueId, out: *mut f64) -> bool {
    match val!(arena, id, false).as_f64() {
        Some(v) => {
            // SAFETY: Each output is null or writable under the C API contract.
            unsafe {
                put(out, v);
            }
            true
        }
        None => false,
    }
}

/// Borrowed pointer into `arena`'s storage - valid as long as `arena` is not freed. Works for
/// `Str`, `Bytes`, and `Symbol` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_as_bytes(
    arena: &MrsArena,
    id: MrsValueId,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
) -> bool {
    let v = val!(arena, id, false);
    let bytes = v.as_bytes().or_else(|| v.as_symbol_bytes());
    match bytes {
        Some(b) => {
            // SAFETY: Each output is null or writable under the C API contract.
            unsafe {
                put(out_ptr, b.as_ptr());
                put(out_len, b.len());
            }
            true
        }
        None => false,
    }
}

/// Borrowed pointer to the value's declared class/module name, if any.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_class_name(
    arena: &MrsArena,
    id: MrsValueId,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
) -> bool {
    match val!(arena, id, false).class_name() {
        Some(b) => {
            // SAFETY: Each output is null or writable under the C API contract.
            unsafe {
                put(out_ptr, b.as_ptr());
                put(out_len, b.len());
            }
            true
        }
        None => false,
    }
}

/// Borrowed pointer to a `Class`/`Module` value's path. Distinct from `mrs_class_name`, which is the value's declared class.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_as_path(
    arena: &MrsArena,
    id: MrsValueId,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
) -> bool {
    match val!(arena, id, false).as_path() {
        Some(b) => {
            // SAFETY: Each output is null or writable under the C API contract.
            unsafe {
                put(out_ptr, b.as_ptr());
                put(out_len, b.len());
            }
            true
        }
        None => false,
    }
}

/// A `Regexp`'s source pattern (borrowed) and its option bits (`1`=ignorecase, `2`=extended,
/// `4`=multiline - combinable).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_as_regexp(
    arena: &MrsArena,
    id: MrsValueId,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
    out_options: *mut u8,
) -> bool {
    match val!(arena, id, false).as_regexp() {
        Some((source, options)) => {
            // SAFETY: Each output is null or writable under the C API contract.
            unsafe {
                put(out_ptr, source.as_ptr());
                put(out_len, source.len());
                put(out_options, options);
            }
            true
        }
        None => false,
    }
}

/// Encoding ids. Bytes are never transcoded. `MRS_ENCODING_ASCII_8BIT` (0) is Ruby's default;
/// `MRS_ENCODING_CUSTOM` (255) means the name is not in the table, so use `mrs_encoding_name`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_encoding_id(arena: &MrsArena, id: MrsValueId, out: *mut u8) -> bool {
    match val!(arena, id, false).encoding_id() {
        Some(v) => {
            // SAFETY: Each output is null or writable under the C API contract.
            unsafe {
                put(out, v);
            }
            true
        }
        None => false,
    }
}

/// Borrowed pointer to the name behind `mrs_encoding_id`. Valid until `arena` is freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_encoding_name(
    arena: &MrsArena,
    id: MrsValueId,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
) -> bool {
    match val!(arena, id, false).encoding_name() {
        Some(b) => {
            // SAFETY: Each output is null or writable under the C API contract.
            unsafe {
                put(out_ptr, b.as_ptr());
                put(out_len, b.len());
            }
            true
        }
        None => false,
    }
}

/// A `Bignum`'s value as a decimal string, in a freshly heap-allocated buffer - release it with
/// `mrs_buffer_free`, exactly like `mrs_dump`'s result. Nothing is allocated or written if either
/// out-parameter is `NULL`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_as_bignum_decimal(
    arena: &MrsArena,
    id: MrsValueId,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> bool {
    match val!(arena, id, false).as_bigint_decimal() {
        Some(text) => {
            // Without both the pointer and the length the buffer could never be freed.
            if !out_ptr.is_null() && !out_len.is_null() {
                let (ptr, len) = leak_bytes(String::into_bytes(text));
                // SAFETY: Each output is null or writable under the C API contract.
                unsafe {
                    put(out_ptr, ptr);
                    put(out_len, len);
                }
            }
            true
        }
        None => false,
    }
}

/// A `Bignum`'s sign and little-endian magnitude bytes, borrowed from the arena. Unlike
/// `mrs_as_bignum_decimal` there is no size limit. Returns `false` for any other kind.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_as_bignum_bytes(
    arena: &MrsArena,
    id: MrsValueId,
    out_negative: *mut bool,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
) -> bool {
    match val!(arena, id, false).as_bignum_bytes() {
        Some((negative, magnitude)) => {
            // SAFETY: Each output is null or writable under the C API contract.
            unsafe {
                put(out_negative, negative);
                put(out_ptr, magnitude.as_ptr());
                put(out_len, magnitude.len());
            }
            true
        }
        None => false,
    }
}

/// A `Hash`'s default value, or `MRS_VALUE_ID_NONE` if it is not a hash or has none.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_hash_default(arena: &MrsArena, id: MrsValueId) -> MrsValueId {
    val!(arena, id, MRS_VALUE_ID_NONE)
        .default_value()
        .map_or(MRS_VALUE_ID_NONE, |v| v.id())
}

/// The number of elements of an `Array` value, `0` for any other kind.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_array_len(arena: &MrsArena, id: MrsValueId) -> u32 {
    val!(arena, id, 0).array().len() as u32
}

/// The element at `index` of an `Array`, or `MRS_VALUE_ID_NONE` when out of range.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_array_get(arena: &MrsArena, id: MrsValueId, index: u32) -> MrsValueId {
    val!(arena, id, MRS_VALUE_ID_NONE)
        .at(index as usize)
        .map_or(MRS_VALUE_ID_NONE, |v| v.id())
}

/// The number of entries of a `Hash` value, `0` for any other kind.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_hash_len(arena: &MrsArena, id: MrsValueId) -> u32 {
    val!(arena, id, 0).entries().len() as u32
}

/// The key of the entry at `index` of a `Hash`, or `MRS_VALUE_ID_NONE` when out of range.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_hash_key_at(arena: &MrsArena, id: MrsValueId, index: u32) -> MrsValueId {
    val!(arena, id, MRS_VALUE_ID_NONE)
        .entry_at(index as usize)
        .map_or(MRS_VALUE_ID_NONE, |(k, _)| k.id())
}

/// The value of the entry at `index` of a `Hash`, or `MRS_VALUE_ID_NONE` when out of range.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_hash_value_at(arena: &MrsArena, id: MrsValueId, index: u32) -> MrsValueId {
    val!(arena, id, MRS_VALUE_ID_NONE)
        .entry_at(index as usize)
        .map_or(MRS_VALUE_ID_NONE, |(_, v)| v.id())
}

/// The number of instance variables or members of a `Struct`/`Object` value, `0` for any other
/// kind.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_members_len(arena: &MrsArena, id: MrsValueId) -> u32 {
    val!(arena, id, 0).members().len() as u32
}

/// Borrowed pointer to the name of the member at `index` of a `Struct`/`Object`. Valid as long as
/// `arena` is not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_member_name_at(
    arena: &MrsArena,
    id: MrsValueId,
    index: u32,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
) -> bool {
    match val!(arena, id, false).member_at(index as usize) {
        Some((name, _)) => {
            // SAFETY: Each output is null or writable under the C API contract.
            unsafe {
                put(out_ptr, name.as_ptr());
                put(out_len, name.len());
            }
            true
        }
        None => false,
    }
}

/// The value of the member at `index` of a `Struct`/`Object`, or `MRS_VALUE_ID_NONE` when out of
/// range.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_member_value_at(arena: &MrsArena, id: MrsValueId, index: u32) -> MrsValueId {
    val!(arena, id, MRS_VALUE_ID_NONE)
        .member_at(index as usize)
        .map_or(MRS_VALUE_ID_NONE, |(_, v)| v.id())
}

/// `mrs_flags` bit: an instance of a subclass of a built-in type (`TYPE_UCLASS`).
pub const MRS_FLAG_USER_CLASS: u8 = 1;
/// `mrs_flags` bit: a `_dump_data` wrapper; `mrs_body` is the value it returned.
pub const MRS_FLAG_DATA: u8 = 2;
/// `mrs_flags` bit: a `marshal_dump` wrapper; `mrs_body` is the value it returned.
pub const MRS_FLAG_USER_MARSHAL: u8 = 4;
/// `mrs_flags` bit: a `_dump` string (`TYPE_USERDEF`).
pub const MRS_FLAG_USER_DEFINED: u8 = 8;
/// `mrs_flags` bit: a module written with the legacy `TYPE_MODULE_OLD` tag.
pub const MRS_FLAG_OLD_MODULE: u8 = 16;
/// `mrs_flags` bit: a hash that compares its keys by identity.
pub const MRS_FLAG_IDENTITY: u8 = 32;

/// How a value was wrapped in the stream, as a mask of `MRS_FLAG_*`: an instance of a built-in
/// type's subclass, `_dump_data`, `marshal_dump`, `_dump`, or a module written with the legacy tag.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_flags(arena: &MrsArena, id: MrsValueId) -> u8 {
    let v = val!(arena, id, 0);
    (u8::from(v.is_user_class()) * MRS_FLAG_USER_CLASS)
        | (u8::from(v.is_data()) * MRS_FLAG_DATA)
        | (u8::from(v.is_user_marshal()) * MRS_FLAG_USER_MARSHAL)
        | (u8::from(v.is_user_defined()) * MRS_FLAG_USER_DEFINED)
        | (u8::from(v.is_old_module()) * MRS_FLAG_OLD_MODULE)
        | (u8::from(v.compare_by_identity()) * MRS_FLAG_IDENTITY)
}

/// The number of modules the value was `extend`ed with.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_extension_count(arena: &MrsArena, id: MrsValueId) -> u32 {
    val!(arena, id, 0).extensions().count() as u32
}

/// Name of the module at `index` among the value's extensions.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_extension_at(
    arena: &MrsArena,
    id: MrsValueId,
    index: u32,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
) -> bool {
    match val!(arena, id, false).extensions().nth(index as usize) {
        Some(name) => {
            // SAFETY: Each output is null or writable under the C API contract.
            unsafe {
                put(out_ptr, name.as_ptr());
                put(out_len, name.len());
            }
            true
        }
        None => false,
    }
}

/// The number of instance variables the value carried besides its encoding (rare).
#[unsafe(no_mangle)]
pub extern "C" fn mrs_extra_ivar_count(arena: &MrsArena, id: MrsValueId) -> u32 {
    val!(arena, id, 0).extra_ivars().count() as u32
}

/// Name of the extra instance variable at `index`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_extra_ivar_name_at(
    arena: &MrsArena,
    id: MrsValueId,
    index: u32,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
) -> bool {
    match val!(arena, id, false).extra_ivars().nth(index as usize) {
        Some((name, _)) => {
            // SAFETY: Each output is null or writable under the C API contract.
            unsafe {
                put(out_ptr, name.as_ptr());
                put(out_len, name.len());
            }
            true
        }
        None => false,
    }
}

/// Value of the extra instance variable at `index`, or `MRS_VALUE_ID_NONE`.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_extra_ivar_value_at(arena: &MrsArena, id: MrsValueId, index: u32) -> MrsValueId {
    val!(arena, id, MRS_VALUE_ID_NONE)
        .extra_ivars()
        .nth(index as usize)
        .map_or(MRS_VALUE_ID_NONE, |(_, v)| v.id())
}

/// The value of the `Hash` entry whose key is the symbol `name`, or `MRS_VALUE_ID_NONE`. A linear
/// scan of the hash: for many lookups on a big hash, walk it once with `mrs_hash_key_at` instead.
///
/// # Safety
///
/// `name` must point to `name_len` readable bytes (it may be `NULL` if `name_len` is `0`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_hash_get_symbol(
    arena: &MrsArena,
    id: MrsValueId,
    name: *const u8,
    name_len: usize,
) -> MrsValueId {
    let wanted = unsafe { bytes_arg(name, name_len) };
    val!(arena, id, MRS_VALUE_ID_NONE)
        .entries()
        .find(|(key, _)| key.as_symbol_bytes() == Some(wanted))
        .map_or(MRS_VALUE_ID_NONE, |(_, v)| v.id())
}

/// The value of the `Object`/`Struct` member called `name` (an ivar may be given with or without its
/// `@`), or `MRS_VALUE_ID_NONE`.
///
/// # Safety
///
/// As `mrs_hash_get_symbol`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_member_get(
    arena: &MrsArena,
    id: MrsValueId,
    name: *const u8,
    name_len: usize,
) -> MrsValueId {
    let wanted = unsafe { bytes_arg(name, name_len) };
    val!(arena, id, MRS_VALUE_ID_NONE)
        .get_bytes(wanted)
        .map_or(MRS_VALUE_ID_NONE, |v| v.id())
}

/// The body of a `marshal_dump`/`_dump_data` wrapper (`MRS_FLAG_DATA` or `MRS_FLAG_USER_MARSHAL` in
/// `mrs_flags`).
///
/// The value those returned, with a class and `extend`s of its own. `MRS_VALUE_ID_NONE` for any
/// other value. Everything else (`mrs_kind`, `mrs_array_get`, ...) already reads through a wrapper to its
/// body, while `mrs_class_name` names the wrapper's own class.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_body(arena: &MrsArena, id: MrsValueId) -> MrsValueId {
    val!(arena, id, MRS_VALUE_ID_NONE)
        .body()
        .map_or(MRS_VALUE_ID_NONE, |v| v.id())
}

/// The version of this library, as `"major.minor.patch"`. A program that loads the library at run time can
/// check it against the header it was built with.
#[unsafe(no_mangle)]
pub const extern "C" fn mrs_version() -> *const core::ffi::c_char {
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr().cast()
}

// -- building and editing: every function refuses what does not fit and changes nothing --

/// Marshal stores a length as a packed `i32`.
const MAX_LEN: usize = i32::MAX as usize;

/// A copy of `len` bytes at `ptr`, `None` if `len` is more than Marshal can store.
unsafe fn bytes_vec(ptr: *const u8, len: usize) -> Option<Vec<u8>> {
    (len <= MAX_LEN).then(|| unsafe { bytes_arg(ptr, len) }.to_vec())
}

/// `count` items at `ptr`, `None` if `count` is more than Marshal can store.
const unsafe fn items_arg<'a, T>(ptr: *const T, count: usize) -> Option<&'a [T]> {
    match count {
        0 => Some(&[]),
        _ if count > MAX_LEN => None,
        _ => Some(unsafe { slice::from_raw_parts(ptr, count) }),
    }
}

/// An object or struct member: a name and the value it holds.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MrsMember {
    pub name: *const u8,
    pub name_len: usize,
    pub value: MrsValueId,
}

unsafe fn members_arg(ptr: *const MrsMember, count: usize) -> Option<Vec<(Vec<u8>, ValueId)>> {
    unsafe { items_arg(ptr, count) }?
        .iter()
        .map(|member| Some((unsafe { bytes_vec(member.name, member.name_len) }?, member.value)))
        .collect()
}

/// A new arena holding only `nil` (also its root).
#[unsafe(no_mangle)]
pub extern "C" fn mrs_arena_new() -> *mut MrsArena {
    Box::into_raw(Box::new(MrsArena::built(Arena::builder())))
}

/// `mrs_arena_new` for data the Ruby `version` (an `MrsRubyVersion`) writes: names, strings and floats are built as
/// it writes them, and what it cannot load is refused. `NULL` for an unknown version.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_arena_new_as(version: u32) -> *mut MrsArena {
    version_arg(version).map_or(core::ptr::null_mut(), |version| {
        Box::into_raw(Box::new(MrsArena::built(Arena::builder_for(version))))
    })
}

/// Rewrites the arena to what the Ruby `version` writes, which its builder functions then follow. The arena is read
/// as the version it already has, or 4.0: load Ruby 1.8 data with `mrs_load_as` first. `encoding` names the encoding
/// to give untagged strings and non-ASCII names for 1.9 and later; pass `NULL, 0` to leave them binary.
///
/// `false`, with the arena unchanged, for an unknown version or an `encoding` above `i32::MAX` bytes
/// (`out_value` gets `MRS_VALUE_ID_NONE`), or if the arena holds something that Ruby cannot load (`out_value` gets
/// the value). `out_reason` gets the reason, as UTF-8 that is not NUL-terminated and stays valid forever.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_convert_to(
    arena: &mut MrsArena,
    version: u32,
    encoding: *const u8,
    encoding_len: usize,
    out_value: *mut MrsValueId,
    out_reason: *mut *const u8,
    out_reason_len: *mut usize,
) -> bool {
    let failure = match (version_arg(version), unsafe { bytes_vec(encoding, encoding_len) }) {
        (Some(version), Some(encoding)) => {
            let untagged = (!encoding.is_empty()).then_some(encoding.as_slice());
            match arena.0.convert_to(version, untagged) {
                Ok(()) => return true,
                Err(error) => (error.value, error.reason),
            }
        }
        (None, _) => (MRS_VALUE_ID_NONE, "unknown Ruby version"),
        (_, None) => (MRS_VALUE_ID_NONE, "encoding name too long"),
    };
    unsafe {
        put(out_value, failure.0);
        put(out_reason, failure.1.as_ptr());
        put(out_reason_len, failure.1.len());
    }
    false
}

/// Pushes a float, written as the arena's Ruby (4.0 without one) writes `value`.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_push_f64(arena: &mut MrsArena, value: f64) -> MrsValueId {
    arena.0.push_f64(value)
}

/// Makes `id` the value `mrs_dump` writes. `false` if `id` is not a node of the arena.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_set_root(arena: &mut MrsArena, id: MrsValueId) -> bool {
    arena.0.set_root(id)
}

#[unsafe(no_mangle)]
pub extern "C" fn mrs_push_nil(arena: &mut MrsArena) -> MrsValueId {
    arena.0.push_nil()
}

#[unsafe(no_mangle)]
pub extern "C" fn mrs_push_bool(arena: &mut MrsArena, value: bool) -> MrsValueId {
    arena.0.push_bool(value)
}

/// Pushes an integer. Ruby's fixnums are 31-bit, so a value outside `-2^30..2^30` is pushed as a bignum.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_push_fixnum(arena: &mut MrsArena, value: i32) -> MrsValueId {
    arena.0.push_fixnum(value)
}

/// Pushes `len` bytes as a binary string (`ASCII-8BIT`). `MRS_VALUE_ID_NONE` if `len` is above `i32::MAX`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_push_bytes(arena: &mut MrsArena, bytes: *const u8, len: usize) -> MrsValueId {
    unsafe { bytes_vec(bytes, len) }.map_or(MRS_VALUE_ID_NONE, |bytes| arena.0.push_bytes(bytes))
}

/// Pushes `len` bytes of UTF-8 text as a string. `MRS_VALUE_ID_NONE` if they are not valid UTF-8 or
/// `len` is above `i32::MAX`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_push_string(arena: &mut MrsArena, text: *const u8, len: usize) -> MrsValueId {
    unsafe { bytes_vec(text, len) }
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .map_or(MRS_VALUE_ID_NONE, |text| arena.0.push_string(text))
}

/// Pushes a string of `len` bytes in the encoding called `encoding` (for example `"Shift_JIS"`); the bytes
/// are stored as they are. `MRS_VALUE_ID_NONE` if either length is above `i32::MAX`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_push_string_with_encoding(
    arena: &mut MrsArena,
    bytes: *const u8,
    len: usize,
    encoding: *const u8,
    encoding_len: usize,
) -> MrsValueId {
    match (unsafe { bytes_vec(bytes, len) }, unsafe {
        bytes_vec(encoding, encoding_len)
    }) {
        (Some(bytes), Some(encoding)) if !encoding.is_empty() => arena.0.push_str_with_encoding_name(bytes, &encoding),
        _ => MRS_VALUE_ID_NONE,
    }
}

/// Pushes a symbol. It is tagged UTF-8 if its bytes are non-ASCII UTF-8, and has no tag (as Ruby writes an
/// ASCII or a binary symbol) otherwise; use `mrs_push_symbol_with_encoding` to say which.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_push_symbol(arena: &mut MrsArena, name: *const u8, len: usize) -> MrsValueId {
    unsafe { bytes_vec(name, len) }.map_or(MRS_VALUE_ID_NONE, |name| arena.0.push_symbol(name))
}

/// Pushes a symbol tagged with the encoding called `encoding` (for example `"Shift_JIS"`; `"ASCII-8BIT"` is no
/// tag at all); the bytes are stored as they are. `MRS_VALUE_ID_NONE` if either length is above `i32::MAX`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_push_symbol_with_encoding(
    arena: &mut MrsArena,
    name: *const u8,
    len: usize,
    encoding: *const u8,
    encoding_len: usize,
) -> MrsValueId {
    match (unsafe { bytes_vec(name, len) }, unsafe {
        bytes_vec(encoding, encoding_len)
    }) {
        (Some(name), Some(encoding)) if !encoding.is_empty() => arena.0.push_symbol_with_encoding_name(name, &encoding),
        _ => MRS_VALUE_ID_NONE,
    }
}

/// Pushes a float from its text as Ruby writes it (`"1.5"`, `"inf"`, `"nan"`, or the text of Ruby 1.9.2 and earlier
/// with its NUL and mantissa bytes), read as Ruby reads it. `MRS_VALUE_ID_NONE` if `len` is above `i32::MAX`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_push_float_text(arena: &mut MrsArena, text: *const u8, len: usize) -> MrsValueId {
    unsafe { bytes_vec(text, len) }.map_or(MRS_VALUE_ID_NONE, |text| arena.0.push_float(text))
}

/// Pushes a bignum from its sign and little-endian magnitude bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_push_bignum(
    arena: &mut MrsArena,
    negative: bool,
    magnitude: *const u8,
    len: usize,
) -> MrsValueId {
    unsafe { bytes_vec(magnitude, len) }.map_or(MRS_VALUE_ID_NONE, |bytes| arena.0.push_bignum(negative, bytes))
}

/// Pushes a regexp. `encoding` names its declared encoding; pass `NULL, 0` for none.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_push_regexp(
    arena: &mut MrsArena,
    source: *const u8,
    len: usize,
    options: u8,
    encoding: *const u8,
    encoding_len: usize,
) -> MrsValueId {
    match (unsafe { bytes_vec(source, len) }, unsafe {
        bytes_vec(encoding, encoding_len)
    }) {
        (Some(source), Some(encoding)) if encoding.is_empty() => arena.0.push_regexp(source, options),
        (Some(source), Some(encoding)) => arena.0.push_regexp_with_encoding_name(source, options, &encoding),
        _ => MRS_VALUE_ID_NONE,
    }
}

/// Pushes a class reference (`Foo::Bar`). `MRS_VALUE_ID_NONE` if `path` is empty.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_push_class(arena: &mut MrsArena, path: *const u8, len: usize) -> MrsValueId {
    unsafe { bytes_vec(path, len) }
        .and_then(|path| arena.0.push_class(path))
        .unwrap_or(MRS_VALUE_ID_NONE)
}

/// Pushes a module reference; `old` writes it with the legacy tag. `MRS_VALUE_ID_NONE` if `path` is empty.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_push_module(arena: &mut MrsArena, path: *const u8, len: usize, old: bool) -> MrsValueId {
    unsafe { bytes_vec(path, len) }
        .and_then(|path| arena.0.push_module(path, old))
        .unwrap_or(MRS_VALUE_ID_NONE)
}

/// Pushes an array of the `count` values in `items`. `MRS_VALUE_ID_NONE` if any is not a node of the arena.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_push_array(arena: &mut MrsArena, items: *const MrsValueId, count: usize) -> MrsValueId {
    unsafe { items_arg(items, count) }
        .and_then(|items| arena.0.push_array(items))
        .unwrap_or(MRS_VALUE_ID_NONE)
}

/// Pushes a hash of `count` entries (`keys[i] => values[i]`). `default_value` is the hash's default, or
/// `MRS_VALUE_ID_NONE` for none. `MRS_VALUE_ID_NONE` if any id is not a node of the arena.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_push_hash(
    arena: &mut MrsArena,
    keys: *const MrsValueId,
    values: *const MrsValueId,
    count: usize,
    default_value: MrsValueId,
) -> MrsValueId {
    let (Some(keys), Some(values)) = (unsafe { items_arg(keys, count) }, unsafe { items_arg(values, count) }) else {
        return MRS_VALUE_ID_NONE;
    };
    let pairs: Vec<(ValueId, ValueId)> = keys.iter().copied().zip(values.iter().copied()).collect();
    let default = (default_value != MRS_VALUE_ID_NONE).then_some(default_value);
    arena.0.push_hash(&pairs, default).unwrap_or(MRS_VALUE_ID_NONE)
}

unsafe fn push_members_c(
    arena: &mut MrsArena,
    is_struct: bool,
    class: *const u8,
    class_len: usize,
    members: *const MrsMember,
    count: usize,
) -> MrsValueId {
    match (unsafe { bytes_vec(class, class_len) }, unsafe {
        members_arg(members, count)
    }) {
        (Some(class), Some(members)) => {
            let built = if is_struct {
                arena.0.push_struct(class, &members)
            } else {
                arena.0.push_object(class, &members)
            };
            built.unwrap_or(MRS_VALUE_ID_NONE)
        }
        _ => MRS_VALUE_ID_NONE,
    }
}

/// Pushes an object of class `class` with the instance variables `members` (names with their `@`).
/// `MRS_VALUE_ID_NONE` if the class is empty or any value is not a node of the arena.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_push_object(
    arena: &mut MrsArena,
    class: *const u8,
    class_len: usize,
    members: *const MrsMember,
    count: usize,
) -> MrsValueId {
    unsafe { push_members_c(arena, false, class, class_len, members, count) }
}

/// Pushes a `Struct` instance of class `class` with the given members; see `mrs_push_object`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_push_struct(
    arena: &mut MrsArena,
    class: *const u8,
    class_len: usize,
    members: *const MrsMember,
    count: usize,
) -> MrsValueId {
    unsafe { push_members_c(arena, true, class, class_len, members, count) }
}

/// Pushes a `marshal_dump` wrapper of class `class` around `body`. `MRS_VALUE_ID_NONE` if the class is empty
/// or `body` is not a node of the arena.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_push_user_marshal(
    arena: &mut MrsArena,
    class: *const u8,
    class_len: usize,
    body: MrsValueId,
) -> MrsValueId {
    unsafe { bytes_vec(class, class_len) }
        .and_then(|class| arena.0.push_user_marshal(class, body))
        .unwrap_or(MRS_VALUE_ID_NONE)
}

/// Pushes a `_dump_data` wrapper; see `mrs_push_user_marshal`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_push_data(
    arena: &mut MrsArena,
    class: *const u8,
    class_len: usize,
    body: MrsValueId,
) -> MrsValueId {
    unsafe { bytes_vec(class, class_len) }
        .and_then(|class| arena.0.push_data(class, body))
        .unwrap_or(MRS_VALUE_ID_NONE)
}

/// Makes `id` an instance of the subclass `class` of its built-in type. `false` unless `id` is a string,
/// regexp, array or hash that is not a `_dump` string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_set_user_class(
    arena: &mut MrsArena,
    id: MrsValueId,
    class: *const u8,
    len: usize,
) -> bool {
    unsafe { bytes_vec(class, len) }.is_some_and(|class| arena.0.set_user_class(id, class))
}

/// Undoes `mrs_set_user_class`; `false` if `id` has none.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_clear_user_class(arena: &mut MrsArena, id: MrsValueId) -> bool {
    arena.0.clear_user_class(id)
}

/// Makes the hash `id` compare its keys by identity (Ruby 3.3+). `false` for any other kind.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_set_compare_by_identity(arena: &mut MrsArena, id: MrsValueId) -> bool {
    arena.0.set_compare_by_identity(id)
}

/// Makes the bytes or string `id` the `_dump` result of `class`. `false` for any other kind.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_set_user_defined(
    arena: &mut MrsArena,
    id: MrsValueId,
    class: *const u8,
    len: usize,
) -> bool {
    unsafe { bytes_vec(class, len) }.is_some_and(|class| arena.0.set_user_defined(id, class))
}

/// Records that `id` was `extend`ed with `module`, after any it already has. `false` for `nil`, a boolean, a
/// fixnum or a symbol, or an empty name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_push_extension(
    arena: &mut MrsArena,
    id: MrsValueId,
    module: *const u8,
    len: usize,
) -> bool {
    unsafe { bytes_vec(module, len) }.is_some_and(|module| arena.0.push_extension(id, module))
}

/// Gives `id` an instance variable `name` (with its `@`) holding `value`, besides its encoding. `false` for
/// `nil`, a boolean, a fixnum or a symbol, an empty name, or a `value` that is not a node of the arena.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_push_extra_ivar(
    arena: &mut MrsArena,
    id: MrsValueId,
    name: *const u8,
    name_len: usize,
    value: MrsValueId,
) -> bool {
    unsafe { bytes_vec(name, name_len) }.is_some_and(|name| arena.0.push_extra_ivar(id, &name, value))
}

/// Points element `index` of the array `id` at `new_value`. `false` if `id` is not an array, `index` is
/// out of range or `new_value` is not a node of the arena.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_set_array_value(arena: &mut MrsArena, id: MrsValueId, index: u32, new_value: MrsValueId) -> bool {
    arena.0.set_array_value(id, index as usize, new_value).is_some()
}

/// Points the key of entry `index` of the hash `id` at `new_key`; `false` as `mrs_set_array_value`.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_set_hash_key(arena: &mut MrsArena, id: MrsValueId, index: u32, new_key: MrsValueId) -> bool {
    arena.0.set_hash_key(id, index as usize, new_key).is_some()
}

/// Points the value of entry `index` of the hash `id` at `new_value`; `false` as `mrs_set_array_value`.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_set_hash_value(arena: &mut MrsArena, id: MrsValueId, index: u32, new_value: MrsValueId) -> bool {
    arena.0.set_hash_value(id, index as usize, new_value).is_some()
}

/// Repoints the default value of the hash `id` at `new_default`. `false` if `id` has no default to replace:
/// this never adds one, so build a hash with a default through `mrs_push_hash`.
#[unsafe(no_mangle)]
pub extern "C" fn mrs_set_hash_default(arena: &mut MrsArena, id: MrsValueId, new_default: MrsValueId) -> bool {
    arena.0.set_hash_default(id, new_default).is_some()
}

/// Points the member `name` of the object or struct `id` at `new_value`; never adds a member. `false` if there
/// is no such member or `new_value` is not a node of the arena.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_set_member_value(
    arena: &mut MrsArena,
    id: MrsValueId,
    name: *const u8,
    name_len: usize,
    new_value: MrsValueId,
) -> bool {
    unsafe { bytes_vec(name, name_len) }.is_some_and(|name| arena.0.set_member_value(id, &name, new_value).is_some())
}

/// Overwrites the fixnum `id` in place (every reference to it sees the change). `false` if it is not a fixnum, or
/// `value` is outside `-2^30..2^30` (see `mrs_push_fixnum`).
#[unsafe(no_mangle)]
pub extern "C" fn mrs_set_fixnum_value(arena: &mut MrsArena, id: MrsValueId, value: i32) -> bool {
    arena.0.set_fixnum_value(id, value).is_some()
}

/// Overwrites the text of the string `id` in place and tags it UTF-8, whatever encoding it had. `false` if `id`
/// is not a string, `text` is not valid UTF-8, or `len` is above `i32::MAX`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_set_string_text(
    arena: &mut MrsArena,
    id: MrsValueId,
    text: *const u8,
    len: usize,
) -> bool {
    unsafe { bytes_vec(text, len) }
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .is_some_and(|text| arena.0.set_string_text(id, text).is_some())
}

/// Overwrites the bytes of the string `id` in place, keeping its encoding tag: `bytes` are taken to be in that
/// encoding, and are not checked. `false` if `id` is not a string with a declared encoding, or `len` is above
/// `i32::MAX`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_set_string_content(
    arena: &mut MrsArena,
    id: MrsValueId,
    bytes: *const u8,
    len: usize,
) -> bool {
    unsafe { bytes_vec(bytes, len) }.is_some_and(|bytes| arena.0.set_str_content(id, bytes).is_some())
}

/// Overwrites the bytes of the `Bytes` value `id` (raw bytes with no declared encoding) in place. `false` if `id`
/// is not one, or `len` is above `i32::MAX`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_set_bytes_content(
    arena: &mut MrsArena,
    id: MrsValueId,
    bytes: *const u8,
    len: usize,
) -> bool {
    unsafe { bytes_vec(bytes, len) }.is_some_and(|bytes| arena.0.set_bytes_content(id, bytes).is_some())
}

/// Overwrites the bytes of the string `id` in place and tags them with the encoding called `encoding` (for
/// example `"Shift_JIS"`); nothing is transcoded or checked. `false` if `id` is not a string, `encoding` is
/// empty, or either length is above `i32::MAX`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_set_string_with_encoding(
    arena: &mut MrsArena,
    id: MrsValueId,
    bytes: *const u8,
    len: usize,
    encoding: *const u8,
    encoding_len: usize,
) -> bool {
    if !matches!(val!(arena, id, false).kind(), Kind::Str | Kind::Bytes) {
        return false;
    }
    match (unsafe { bytes_vec(bytes, len) }, unsafe {
        bytes_vec(encoding, encoding_len)
    }) {
        (Some(bytes), Some(encoding)) if !encoding.is_empty() && arena.0.set_encoding_name(id, &encoding) => {
            if val!(arena, id, false).kind() == Kind::Bytes {
                arena.0.set_bytes_content(id, bytes).is_some()
            } else {
                arena.0.set_str_content(id, bytes).is_some()
            }
        }
        _ => false,
    }
}

/// Changes the declared encoding of the string, regexp or symbol `id` to the one with `encoding_id` (see
/// `mrs_encoding_id`), without touching its bytes - like `force_encoding`. `false` for any other kind of value,
/// or an id outside the table (including `MRS_ENCODING_CUSTOM`; use `mrs_set_encoding_name` for those).
#[unsafe(no_mangle)]
pub extern "C" fn mrs_set_encoding(arena: &mut MrsArena, id: MrsValueId, encoding_id: u8) -> bool {
    arena.0.set_encoding(id, encoding_id)
}

/// `mrs_set_encoding` for an encoding known by its name, which may be one this library has no id for.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_set_encoding_name(
    arena: &mut MrsArena,
    id: MrsValueId,
    encoding: *const u8,
    len: usize,
) -> bool {
    unsafe { bytes_vec(encoding, len) }.is_some_and(|name| !name.is_empty() && arena.0.set_encoding_name(id, &name))
}

/// `mrs_set_mantissa_bytes` mode: each float keeps the mantissa bytes it was loaded or built with (the default).
pub const MRS_MANTISSA_KEEP: u8 = 0;
/// `mrs_set_mantissa_bytes` mode: no float is written with mantissa bytes.
pub const MRS_MANTISSA_NEVER: u8 = 1;
/// `mrs_set_mantissa_bytes` mode: every float that has mantissa bytes is written with them.
pub const MRS_MANTISSA_ALWAYS: u8 = 2;

/// Sets how `mrs_dump` writes the mantissa bytes Ruby 1.9.2 and earlier append to a float's text: one of the
/// `MRS_MANTISSA_*` modes. `false`, with the arena unchanged, for any other `mode`.
#[unsafe(no_mangle)]
pub const extern "C" fn mrs_set_mantissa_bytes(arena: &mut MrsArena, mode: u8) -> bool {
    let mode = match mode {
        MRS_MANTISSA_KEEP => None,
        MRS_MANTISSA_NEVER => Some(false),
        MRS_MANTISSA_ALWAYS => Some(true),
        _ => return false,
    };
    arena.0.set_mantissa_bytes(mode);
    true
}

#[cfg(test)]
mod tests;
