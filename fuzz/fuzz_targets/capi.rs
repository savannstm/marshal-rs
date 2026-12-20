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
#[allow(clippy::option_if_let_else)]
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

/// Drives the builder and mutation API with arbitrary ids and names: whatever it accepts must dump to something that
/// loads and dumps to the same bytes.
fn mutate(data: &[u8]) {
    let version = (data.first().copied().unwrap_or(0) % 9).checked_sub(1).map(u32::from);
    // Stable takes no `extern "C" fn` item where a closure is expected, which nightly clippy suggests.
    #[allow(clippy::redundant_closure)]
    let arena = version.map_or_else(|| mrs_arena_new(), |version| mrs_arena_new_as(version));
    // SAFETY: just returned, non-null, and only used here until it is freed below.
    let built = unsafe { &mut *arena };
    for op in data.get(1..).unwrap_or_default().chunks(4).take(128) {
        let byte = |at: usize| op.get(at).copied().unwrap_or(0);
        let kind = byte(0);
        // Ids are small on purpose, so most of them are real nodes and some are not.
        let (a, b, c) = (
            u32::from(byte(1)) % 24,
            u32::from(byte(2)) % 24,
            u32::from(byte(3)) % 24,
        );
        let name: &[u8] = match a % 6 {
            0 => b"A",
            1 => b"@z",
            2 => b"E",
            3 => b"encoding",
            4 => "é".as_bytes(),
            _ => b"",
        };
        let (text, len) = (name.as_ptr(), name.len());
        let encoding: &[u8] = if c % 2 == 0 { b"Shift_JIS" } else { b"Bogus" };
        let (tag, tag_len) = (encoding.as_ptr(), encoding.len());
        let members = [MrsMember {
            name: text,
            name_len: len,
            value: b,
        }];
        // SAFETY: every pointer is to a live slice or array of the length passed, and `built` is the live arena.
        unsafe {
            match kind % 40 {
                0 => _ = mrs_push_nil(built),
                1 => _ = mrs_push_bool(built, a % 2 == 0),
                2 => _ = mrs_push_fixnum(built, a as i32 - 12),
                3 => _ = mrs_push_f64(built, f64::from(a) / f64::from(b)),
                4 => _ = mrs_push_float_text(built, text, len),
                5 => _ = mrs_push_bignum(built, b % 2 == 0, text, len),
                6 => _ = mrs_push_bytes(built, text, len),
                7 => _ = mrs_push_string_with_encoding(built, text, len, tag, tag_len),
                8 => _ = mrs_push_symbol_with_encoding(built, text, len, tag, tag_len),
                9 => _ = mrs_push_regexp(built, text, len, c as u8, tag, tag_len),
                10 => _ = mrs_push_class(built, text, len),
                11 => _ = mrs_push_module(built, text, len, b % 2 == 0),
                12 => {
                    let (keys, values) = ([a, b], [b, c]);
                    _ = mrs_push_hash(built, keys.as_ptr(), values.as_ptr(), 2, c);
                }
                13 => _ = mrs_push_object(built, text, len, members.as_ptr(), 1),
                14 => _ = mrs_push_struct(built, text, len, members.as_ptr(), 1),
                15 => _ = mrs_push_user_marshal(built, text, len, b),
                16 => _ = mrs_push_data(built, text, len, b),
                17 => _ = mrs_push_array(built, [a, b, c].as_ptr(), 3),
                18 => _ = mrs_set_user_class(built, b, text, len),
                19 => _ = mrs_clear_user_class(built, b),
                20 => _ = mrs_set_compare_by_identity(built, b),
                21 => _ = mrs_set_user_defined(built, b, text, len),
                22 => _ = mrs_push_extension(built, b, text, len),
                23 => _ = mrs_push_extra_ivar(built, b, text, len, c),
                24 => _ = mrs_set_array_value(built, a, b % 4, c),
                25 => _ = mrs_set_hash_key(built, a, b % 4, c),
                26 => _ = mrs_set_hash_value(built, a, b % 4, c),
                27 => _ = mrs_set_hash_default(built, b, c),
                28 => _ = mrs_set_member_value(built, b, text, len, c),
                29 => _ = mrs_set_fixnum_value(built, b, c as i32 - 12),
                30 => _ = mrs_set_string_text(built, b, text, len),
                31 => _ = mrs_set_string_content(built, b, text, len),
                32 => _ = mrs_set_bytes_content(built, b, text, len),
                33 => _ = mrs_set_string_with_encoding(built, b, text, len, tag, tag_len),
                34 => _ = mrs_set_encoding(built, b, c as u8),
                35 => _ = mrs_set_encoding_name(built, b, tag, tag_len),
                36 => _ = mrs_push_symbol(built, text, len),
                37 => _ = mrs_push_string(built, text, len),
                38 => _ = mrs_set_mantissa_bytes(built, a as u8 % 4),
                _ => _ = mrs_set_root(built, b),
            }
        }
    }
    let dumped = dump(built);
    // A versioned arena writes floats as its Ruby does, which only that version reads back byte for byte.
    if let Some(version) = version {
        // SAFETY: `dumped` is a live slice. A null `out_error` is allowed, and `back` is non-null and freed once.
        unsafe {
            let back = mrs_load_as(dumped.as_ptr(), dumped.len(), version, ptr::null_mut());
            assert!(!back.is_null(), "mutated dump does not load");
            assert!(dump(&*back) == dumped, "mutated dump does not round-trip");
            mrs_arena_free(back);
        }
    } else {
        assert_eq!(
            load_and_dump(&dumped).as_deref(),
            Some(dumped.as_slice()),
            "mutated dump does not round-trip"
        );
    }
    // SAFETY: freed exactly once, after `built` is last used.
    unsafe { mrs_arena_free(arena) };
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
    let w = &raw mut writer;
    // Values still owed by each open container; `true` marks an `Ivar`, whose pair count follows its value.
    let mut open: Vec<(u64, bool)> = Vec::new();
    // SAFETY: `reader` is live until freed below, `w` points at a live writer over `out`, and the reader lends `data`
    // and `name` out of the input with their lengths.
    unsafe {
        let _ = mrs_write_header(w);
        let mut token = std::mem::MaybeUninit::<MrsToken>::uninit();
        'stream: for _ in 0..64 {
            if !mrs_reader_next(reader, token.as_mut_ptr()) {
                break;
            }
            let tok = token.assume_init();
            touch(tok.data, tok.data_len);
            touch(tok.name, tok.name_len);
            let count = u64::from(tok.count);
            let mut owed = 0;
            match tok.kind {
                MrsTokenKind::Nil => _ = mrs_write_nil(w),
                MrsTokenKind::True | MrsTokenKind::False => _ = mrs_write_bool(w, tok.kind == MrsTokenKind::True),
                MrsTokenKind::Fixnum => _ = mrs_write_fixnum(w, tok.value),
                MrsTokenKind::Bignum => _ = mrs_write_bignum(w, tok.negative, tok.data, tok.data_len),
                MrsTokenKind::Float => _ = mrs_write_float(w, tok.data, tok.data_len),
                MrsTokenKind::String => _ = mrs_write_string(w, tok.data, tok.data_len),
                MrsTokenKind::Symbol => {
                    let _ = mrs_write_symbol(w, tok.data, tok.data_len);
                    let _ = mrs_write_symbol_link(w, tok.count);
                }
                MrsTokenKind::Link => _ = mrs_write_object_link(w, tok.count),
                MrsTokenKind::Regexp => _ = mrs_write_regexp(w, tok.data, tok.data_len, tok.options),
                MrsTokenKind::Array => {
                    let _ = mrs_write_array_header(w, tok.count);
                    owed = count;
                }
                MrsTokenKind::Hash => {
                    let _ = mrs_write_hash_header(w, tok.count, tok.has_default);
                    owed = count * 2 + u64::from(tok.has_default);
                }
                MrsTokenKind::Struct | MrsTokenKind::Object => {
                    let _ = mrs_write_len(w, tok.count);
                    owed = count * 2;
                }
                MrsTokenKind::UserMarshal | MrsTokenKind::Data | MrsTokenKind::UserClass | MrsTokenKind::Extended => {
                    owed = 1;
                }
                MrsTokenKind::Ivar => {
                    let _ = mrs_write_byte(w, b'I');
                    open.push((1, true));
                    continue;
                }
                MrsTokenKind::Class | MrsTokenKind::Module | MrsTokenKind::OldModule | MrsTokenKind::UserDefined => {}
            }
            if owed > 0 {
                open.push((owed, false));
                continue;
            }
            // A value is complete: close every container it was the last of.
            while let Some(top) = open.last_mut() {
                top.0 -= 1;
                if top.0 > 0 {
                    break;
                }
                if open.pop().is_some_and(|(_, ivar)| ivar) {
                    let mut pairs = 0u32;
                    if !mrs_reader_next_ivar_count(reader, &raw mut pairs) {
                        break 'stream;
                    }
                    if pairs > 0 {
                        open.push((u64::from(pairs) * 2, false));
                        break;
                    }
                }
            }
        }
        black_box(mrs_reader_error(reader));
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

    let mut load_error = std::mem::MaybeUninit::<MrsLoadError>::uninit();
    // SAFETY: `data` is a live slice, the error is writable, and the returned arena is freed once.
    unsafe { mrs_arena_free(mrs_load_ex(data.as_ptr(), data.len(), load_error.as_mut_ptr())) };

    versioned(data, version, target);
    many(data, (options & 8 != 0).then_some(version));
    build(data);
    mutate(data);
    tokens(data);
}

fn main() {
    afl::fuzz!(|data: &[u8]| run(data));
}
