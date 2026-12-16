//! Drives the C ABI the way a C caller does. Loads the raw input every way there is and walks every value through the
//! accessors, which must terminate on cyclic input, then checks that its dump loads back. Builds an arena from the
//! input's chunks and checks the same round trip.

use marshal_rs_capi::*;
use std::{collections::HashSet, hint::black_box, ptr, slice};

/// Copies out the dump of `arena` and frees the C buffer.
fn dump(arena: &MrsArena) -> Vec<u8> {
    let mut len = 0usize;
    // SAFETY: `arena` is a valid handle, and `len` is a writable `usize`.
    let dumped = unsafe { mrs_dump(arena, &raw mut len) };
    // SAFETY: `mrs_dump` returns `len` initialized bytes, which stay valid until `mrs_buffer_free` below.
    let bytes = unsafe { slice::from_raw_parts(dumped, len) }.to_vec();
    // SAFETY: `(dumped, len)` is the pair `mrs_dump` returned, freed once.
    unsafe { mrs_buffer_free(dumped, len) };
    bytes
}

/// Loads `bytes` and dumps the result, or returns `None` if the C API refuses them.
fn load_and_dump(bytes: &[u8]) -> Option<Vec<u8>> {
    // SAFETY: `bytes` is a live slice, so its pointer is readable for `bytes.len()` bytes. A null `out_error` is allowed.
    let arena = unsafe { mrs_load(bytes.as_ptr(), bytes.len(), ptr::null_mut()) };
    if arena.is_null() {
        return None;
    }
    // SAFETY: `arena` is non-null and was just returned by `mrs_load`, so it is a live arena that nothing else holds.
    let dumped = dump(unsafe { &*arena });
    // SAFETY: `arena` is the non-null handle from `mrs_load` above, and nothing has freed it yet.
    unsafe { mrs_arena_free(arena) };
    Some(dumped)
}

/// Reads the bytes an accessor lent out, so the sanitizer checks that the pointer and length are valid.
fn touch(text: *const u8, len: usize) {
    if len == 0 {
        return;
    }
    // SAFETY: the accessor that wrote `(text, len)` lent `len` readable bytes, which live as long as the arena.
    let bytes = unsafe { slice::from_raw_parts(text, len) };
    black_box(bytes.iter().fold(0u8, |sum, &byte| sum ^ byte));
}

/// Calls every accessor on every value reachable from the root, whatever its kind, so that the refusals run too.
/// Cyclic input revisits ids, so each one is walked once.
fn walk(arena: &MrsArena) {
    let mut seen = HashSet::new();
    let mut pending = vec![unsafe { mrs_root(arena) }];

    while let Some(id) = pending.pop() {
        if id == MRS_VALUE_ID_NONE || !seen.insert(id) {
            continue;
        }
        unsafe {
            black_box((mrs_kind(arena, id), mrs_flags(arena, id)));
            scalars(arena, id);

            for index in 0..mrs_array_len(arena, id) {
                pending.push(mrs_array_get(arena, id, index));
            }
            for index in 0..mrs_hash_len(arena, id) {
                pending.push(mrs_hash_key_at(arena, id, index));
                pending.push(mrs_hash_value_at(arena, id, index));
            }
            for index in 0..mrs_members_len(arena, id) {
                lent(|name, len| mrs_member_name_at(arena, id, index, name, len));
                pending.push(mrs_member_value_at(arena, id, index));
            }
            for index in 0..mrs_extra_ivar_count(arena, id) {
                lent(|name, len| mrs_extra_ivar_name_at(arena, id, index, name, len));
                pending.push(mrs_extra_ivar_value_at(arena, id, index));
            }
            for index in 0..mrs_extension_count(arena, id) {
                lent(|name, len| mrs_extension_at(arena, id, index, name, len));
            }
            pending.push(mrs_hash_get_symbol(arena, id, b"a".as_ptr(), 1));
            pending.push(mrs_member_get(arena, id, b"a".as_ptr(), 1));
            pending.push(mrs_hash_default(arena, id));
            pending.push(mrs_body(arena, id));
        }
    }
}

/// Runs an accessor that lends out bytes, and reads them.
fn lent(accessor: impl FnOnce(*mut *const u8, *mut usize) -> bool) {
    let mut text: *const u8 = ptr::null();
    let mut len = 0usize;
    if accessor(&raw mut text, &raw mut len) {
        touch(text, len);
    }
}

fn scalars(arena: &MrsArena, id: MrsValueId) {
    let (mut boolean, mut integer, mut float, mut byte) = (false, 0i64, 0f64, 0u8);
    // SAFETY (all blocks here): every out-pointer is a live local of the type the accessor writes.
    unsafe {
        mrs_as_bool(arena, id, &raw mut boolean);
        mrs_as_i64(arena, id, &raw mut integer);
        mrs_as_f64(arena, id, &raw mut float);
        mrs_encoding_id(arena, id, &raw mut byte);
    }
    lent(|text, len| unsafe { mrs_as_bytes(arena, id, text, len) });
    lent(|text, len| unsafe { mrs_class_name(arena, id, text, len) });
    lent(|text, len| unsafe { mrs_as_path(arena, id, text, len) });
    lent(|text, len| unsafe { mrs_encoding_name(arena, id, text, len) });
    lent(|text, len| unsafe { mrs_as_regexp(arena, id, text, len, &raw mut byte) });
    lent(|text, len| unsafe { mrs_as_bignum_bytes(arena, id, &raw mut boolean, text, len) });

    let mut decimal: *mut u8 = ptr::null_mut();
    let mut len = 0usize;
    // SAFETY: both out-pointers are live locals.
    if unsafe { mrs_as_bignum_decimal(arena, id, &raw mut decimal, &raw mut len) } {
        touch(decimal, len);
        // SAFETY: `(decimal, len)` is the pair just returned, freed once.
        unsafe { mrs_buffer_free(decimal, len) };
    }
}

/// Builds an arena from the input's chunks, as bytes, strings and symbols inside one array. Its dump must load back to
/// the same bytes.
fn build(data: &[u8]) {
    let arena = mrs_arena_new();
    // SAFETY: `mrs_arena_new` just returned this non-null arena, and only this function uses it before `mrs_arena_free`.
    let built = unsafe { &mut *arena };

    let mut items = Vec::new();
    for chunk in data.chunks(5).take(64) {
        let (chunk_ptr, chunk_len) = (chunk.as_ptr(), chunk.len());
        // SAFETY: `chunk` is a live slice, so `chunk_ptr` is readable for `chunk_len` bytes, and `built` is the live arena.
        let ids = unsafe {
            [
                mrs_push_bytes(built, chunk_ptr, chunk_len),
                mrs_push_string(built, chunk_ptr, chunk_len),
                mrs_push_symbol(built, chunk_ptr, chunk_len),
            ]
        };
        // Text that is not valid UTF-8 has no string value, so its id is `MRS_VALUE_ID_NONE`.
        items.extend(ids.into_iter().filter(|&id| id != MRS_VALUE_ID_NONE));
    }

    // SAFETY: `items` is a live slice of `items.len()` ids, and `built` is the live arena.
    let root = unsafe { mrs_push_array(built, items.as_ptr(), items.len()) };
    if root != MRS_VALUE_ID_NONE && unsafe { mrs_set_root(built, root) } {
        let dumped = dump(built);
        assert_eq!(
            load_and_dump(&dumped).as_deref(),
            Some(dumped.as_slice()),
            "built dump does not round-trip"
        );
    }

    // SAFETY: `arena` came from `mrs_arena_new` and is freed exactly once, after `built` is last used.
    unsafe { mrs_arena_free(arena) };
}

/// `mrs_load_as` and `mrs_convert_to`: whatever comes out must load as the Ruby it was written for.
fn versioned(data: &[u8], version: u32, target: u32) {
    // SAFETY: `data` is a live slice. A null `out_error` is allowed.
    let arena = unsafe { mrs_load_as(data.as_ptr(), data.len(), version, ptr::null_mut()) };
    if arena.is_null() {
        return;
    }
    // SAFETY: `arena` is non-null, just returned, and only used here until it is freed below.
    let loaded = unsafe { &mut *arena };
    walk(loaded);

    let (mut value, mut reason, mut reason_len) = (0, ptr::null(), 0);
    // SAFETY: the encoding is a static byte string of the length passed, and the out-pointers are live locals.
    let converted = unsafe {
        mrs_convert_to(
            loaded,
            target,
            b"UTF-8".as_ptr(),
            5,
            &raw mut value,
            &raw mut reason,
            &raw mut reason_len,
        )
    };
    if !converted {
        touch(reason, reason_len);
    }
    let dumped = dump(loaded);
    let written_for = if converted { target } else { version };
    // SAFETY: `dumped` is a live slice. A null `out_error` is allowed.
    let back = unsafe { mrs_load_as(dumped.as_ptr(), dumped.len(), written_for, ptr::null_mut()) };
    assert!(!back.is_null(), "versioned dump does not load");
    // SAFETY: both are live handles that are freed once.
    unsafe {
        mrs_arena_free(back);
        mrs_arena_free(arena);
    }
}

/// `mrs_load_many`: the arenas share one copy of the input, which must outlive the list they were taken from.
fn many(data: &[u8], version: Option<u32>) {
    // SAFETY: `data` is a live slice. A null `out_error` is allowed.
    let list = unsafe {
        match version {
            Some(version) => mrs_load_many_as(data.as_ptr(), data.len(), version, ptr::null_mut()),
            None => mrs_load_many(data.as_ptr(), data.len(), ptr::null_mut()),
        }
    };
    if list.is_null() {
        return;
    }
    // SAFETY: `list` is non-null and only used here until it is freed.
    let arenas: Vec<_> = unsafe {
        let list = &mut *list;
        // Every other arena is taken; the list frees the rest.
        (0..mrs_arena_list_len(list))
            .step_by(2)
            .map(|index| mrs_arena_list_take(list, index))
            .collect()
    };
    // SAFETY: `list` is freed once.
    unsafe { mrs_arena_list_free(list) };
    for arena in arenas {
        // SAFETY: a taken arena is non-null, owned by the caller, and freed once.
        unsafe {
            walk(&*arena);
            mrs_arena_free(arena);
        }
    }
}

/// Drives the streaming C token reader and writer on arbitrary bytes.
fn tokens(data: &[u8]) {
    let reader = unsafe { mrs_reader_new(data.as_ptr(), data.len(), ptr::null_mut()) };
    if reader.is_null() {
        return;
    }
    let mut out = [0u8; 256];
    let mut writer = MrsWriter {
        data: out.as_mut_ptr(),
        capacity: out.len(),
        len: 0,
    };
    unsafe {
        let _ = mrs_write_header(&raw mut writer);
        let mut token = std::mem::MaybeUninit::<MrsToken>::uninit();
        for _ in 0..64 {
            if !mrs_reader_next(reader, token.as_mut_ptr()) {
                break;
            }
            let tok = token.assume_init();
            match tok.kind {
                MrsTokenKind::Fixnum => {
                    let _ = mrs_write_fixnum(&raw mut writer, tok.value);
                }
                MrsTokenKind::Str => {
                    touch(tok.data, tok.data_len);
                    let _ = mrs_write_string(&raw mut writer, tok.data, tok.data_len);
                }
                MrsTokenKind::Symbol => {
                    touch(tok.data, tok.data_len);
                    let _ = mrs_write_symbol(&raw mut writer, tok.data, tok.data_len);
                }
                MrsTokenKind::BeginArray => {
                    let _ = mrs_write_array_header(&raw mut writer, tok.count);
                }
                MrsTokenKind::BeginIvar => {
                    let mut count = 0u32;
                    let _ = mrs_reader_next_ivar_count(reader, &raw mut count);
                }
                _ => {}
            }
        }
        mrs_reader_free(reader);
    }
}

fn run(data: &[u8]) {
    // Options come from the last byte without consuming it, so that the input stays a plain Marshal stream.
    let options = data.last().copied().unwrap_or(0);
    // 8 is not a version.
    let (version, target) = (u32::from(options % 9), u32::from((options >> 4) % 9));

    // SAFETY: `data` is a live slice, so its pointer is readable for `data.len()` bytes. A null `out_error` is allowed.
    let arena = unsafe { mrs_load(data.as_ptr(), data.len(), ptr::null_mut()) };
    if !arena.is_null() {
        // SAFETY: `arena` is non-null and was just returned by `mrs_load`, so it is a live arena until `mrs_arena_free`.
        let loaded = unsafe { &*arena };
        walk(loaded);
        let dumped = dump(loaded);
        assert_eq!(
            load_and_dump(&dumped).as_deref(),
            Some(dumped.as_slice()),
            "dump does not round-trip"
        );
        // SAFETY: `arena` is the non-null handle from `mrs_load`, and `loaded` is not used after this.
        unsafe { mrs_arena_free(arena) };
    }

    versioned(data, version, target);
    many(data, (options & 8 != 0).then_some(version));
    build(data);
    tokens(data);
}

fn main() {
    afl::fuzz!(|data: &[u8]| run(data));
}
