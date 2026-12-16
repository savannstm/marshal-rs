use super::*;
use core::ptr::{null, null_mut};

unsafe fn load_bytes(bytes: &[u8]) -> *mut MrsArena {
    unsafe { mrs_load(bytes.as_ptr(), bytes.len(), null_mut()) }
}

unsafe fn dump_bytes(arena: *const MrsArena) -> Vec<u8> {
    unsafe {
        let mut len = 0;
        let ptr = mrs_dump(arena, &raw mut len);
        let bytes = slice::from_raw_parts(ptr, len).to_vec();
        mrs_buffer_free(ptr, len);
        bytes
    }
}

#[test]
fn load_reports_why_and_where() {
    let mut error = NO_ERROR;
    unsafe {
        assert!(mrs_load_ex(null(), 0, &raw mut error).is_null());
    }
    assert_eq!(error.code, MrsError::InvalidHeader);

    let bytes = b"\x04\x080x";
    unsafe {
        assert!(mrs_load_ex(bytes.as_ptr(), bytes.len(), &raw mut error).is_null());
    }
    assert_eq!((error.code, error.offset), (MrsError::TrailingData, 3));
    // `NULL` for the error is allowed
    unsafe {
        assert!(mrs_load(bytes.as_ptr(), bytes.len(), null_mut()).is_null());
    }
}

#[test]
fn out_parameters_may_be_null_and_uninitialized_memory_is_fine() {
    unsafe {
        let arena = load_bytes(b"\x04\x08i\x06");
        let root = mrs_root(&*arena);
        assert!(mrs_as_i64(&*arena, root, null_mut()));
        let mut value = core::mem::MaybeUninit::<i64>::uninit();
        assert!(mrs_as_i64(&*arena, root, value.as_mut_ptr()));
        assert_eq!(value.assume_init(), 1);
        assert!(!mrs_as_bool(&*arena, root, null_mut()));
        assert!(!mrs_as_bytes(&*arena, root, null_mut(), null_mut()));
        mrs_arena_free(arena);
    }
}

#[test]
fn strings_borrow_from_one_copy_of_the_input_and_outlive_the_callers_buffer() {
    unsafe {
        let arena = {
            let mut input = b"\x04\x08I\"\x08abc\x06:\x06ET".to_vec();
            let arena = load_bytes(&input);
            // Overwritten, not only dropped: reading freed-but-intact memory would otherwise pass.
            input.fill(0xAA);
            arena
        };
        let (mut ptr, mut len) = (null(), 0);
        assert!(mrs_as_bytes(&*arena, mrs_root(&*arena), &raw mut ptr, &raw mut len));
        assert_eq!(slice::from_raw_parts(ptr, len), b"abc");
        assert_eq!(dump_bytes(arena), b"\x04\x08I\"\x08abc\x06:\x06ET");
        mrs_arena_free(arena);
    }
}

#[test]
fn many_streams_come_out_one_by_one() {
    unsafe {
        let bytes = b"\x04\x08i\x06\x04\x080";
        let mut error = NO_ERROR;
        let list = mrs_load_many(bytes.as_ptr(), bytes.len(), &raw mut error);
        assert!(!list.is_null());
        assert_eq!(mrs_arena_list_len(&*list), 2);
        let first = mrs_arena_list_take(&mut *list, 0);
        assert!(!first.is_null());
        assert!(mrs_arena_list_take(&mut *list, 0).is_null());
        assert!(mrs_arena_list_take(&mut *list, 2).is_null());
        // an arena taken out outlives the list, and the one left behind is freed with it
        mrs_arena_list_free(list);
        assert_eq!(dump_bytes(first), b"\x04\x08i\x06");
        mrs_arena_free(first);
    }
}

#[test]
fn builder_refuses_what_does_not_fit_and_builds_everything_else() {
    unsafe {
        let arena = &mut *mrs_arena_new();
        let one = mrs_push_fixnum(arena, 1);
        let text = mrs_push_string(arena, b"hi".as_ptr(), 2);
        assert_eq!(mrs_push_string(arena, b"\xff".as_ptr(), 1), MRS_VALUE_ID_NONE);
        let float = mrs_push_float_text(arena, b"1.5".as_ptr(), 3);
        let symbol = mrs_push_symbol(arena, b"k".as_ptr(), 1);
        assert_eq!(mrs_push_class(arena, null(), 0), MRS_VALUE_ID_NONE);

        let hash = mrs_push_hash(arena, [symbol].as_ptr(), [one].as_ptr(), 1, float);
        assert_ne!(hash, MRS_VALUE_ID_NONE);
        assert_eq!(
            mrs_push_hash(arena, [999].as_ptr(), [one].as_ptr(), 1, MRS_VALUE_ID_NONE),
            MRS_VALUE_ID_NONE
        );

        let member = MrsMember {
            name: b"@a".as_ptr(),
            name_len: 2,
            value: text,
        };
        let object = mrs_push_object(arena, b"Foo".as_ptr(), 3, &raw const member, 1);
        assert_ne!(object, MRS_VALUE_ID_NONE);
        assert_eq!(mrs_push_object(arena, null(), 0, null(), 0), MRS_VALUE_ID_NONE);
        assert!(mrs_set_member_value(arena, object, b"a".as_ptr(), 1, one));
        assert!(!mrs_set_member_value(arena, object, b"missing".as_ptr(), 7, one));
        assert!(mrs_push_extension(arena, object, b"M".as_ptr(), 1));
        assert!(!mrs_push_extension(arena, one, b"M".as_ptr(), 1));
        assert!(mrs_push_extra_ivar(arena, object, b"@z".as_ptr(), 2, one));

        let wrapper = mrs_push_user_marshal(arena, b"W".as_ptr(), 1, object);
        assert_ne!(wrapper, MRS_VALUE_ID_NONE);
        assert_eq!(mrs_body(arena, wrapper), object);
        let items = [wrapper, hash];
        let array = mrs_push_array(arena, items.as_ptr(), 2);
        assert!(mrs_set_root(arena, array));
        assert!(mrs_set_user_class(arena, array, b"MyArray".as_ptr(), 7));
        assert!(!mrs_set_user_class(arena, object, b"X".as_ptr(), 1));

        let bytes = dump_bytes(arena);
        let back = load_bytes(&bytes);
        assert!(!back.is_null());
        assert_eq!(dump_bytes(back), bytes);
        mrs_arena_free(back);
        mrs_arena_free(arena);
    }
}

#[test]
fn dump_pointers_and_bignum_text_are_freed_exactly() {
    unsafe {
        let arena = load_bytes(b"\x04\x08l+\x07\x01\x02\x03\x04");
        let (mut ptr, mut len) = (null_mut(), 0);
        assert!(mrs_as_bignum_decimal(
            &*arena,
            mrs_root(&*arena),
            &raw mut ptr,
            &raw mut len
        ));
        assert_eq!(slice::from_raw_parts(ptr, len), b"67305985");
        mrs_buffer_free(ptr, len);
        // with nowhere to put the text nothing is allocated, so nothing leaks
        assert!(mrs_as_bignum_decimal(
            &*arena,
            mrs_root(&*arena),
            null_mut(),
            null_mut()
        ));
        mrs_arena_free(arena);
    }
}

#[test]
fn encodings_of_strings_and_symbols_can_be_read_and_changed() {
    unsafe fn name_of(arena: &MrsArena, id: MrsValueId) -> Vec<u8> {
        unsafe {
            let (mut ptr, mut len) = (null(), 0);
            assert!(mrs_encoding_name(arena, id, &raw mut ptr, &raw mut len));
            slice::from_raw_parts(ptr, len).to_vec()
        }
    }

    unsafe {
        let arena = &mut *mrs_arena_new();
        let text = mrs_push_string_with_encoding(arena, b"abc".as_ptr(), 3, b"Shift_JIS".as_ptr(), 9);
        let symbol = mrs_push_symbol_with_encoding(arena, b"\x83A".as_ptr(), 2, b"Shift_JIS".as_ptr(), 9);
        let one = mrs_push_fixnum(arena, 1);
        assert_eq!(name_of(arena, text), b"Shift_JIS");
        assert_eq!(name_of(arena, symbol), b"Shift_JIS");

        // `force_encoding`: the bytes stay, the tag changes - a name the table does not have included
        assert!(mrs_set_encoding_name(arena, symbol, b"EUC-JP".as_ptr(), 6));
        assert_eq!(name_of(arena, symbol), b"EUC-JP");
        assert!(mrs_set_encoding_name(arena, text, b"Made-Up".as_ptr(), 7));
        let mut id = 0;
        assert!(mrs_encoding_id(arena, text, &raw mut id));
        assert_eq!(id, MRS_ENCODING_CUSTOM);
        assert_eq!(name_of(arena, text), b"Made-Up");
        assert!(mrs_set_encoding(arena, text, 0));
        assert_eq!(name_of(arena, text), b"ASCII-8BIT");

        // new text is UTF-8 whatever the old was; new bytes can say what they are
        assert!(mrs_set_string_text(arena, text, b"yo".as_ptr(), 2));
        assert_eq!(name_of(arena, text), b"UTF-8");
        assert!(mrs_set_string_with_encoding(
            arena,
            text,
            b"\x83A".as_ptr(),
            2,
            b"Shift_JIS".as_ptr(),
            9
        ));
        assert_eq!(name_of(arena, text), b"Shift_JIS");
        assert!(mrs_set_string_content(arena, text, b"\x83B".as_ptr(), 2));
        assert_eq!(name_of(arena, text), b"Shift_JIS");
        assert!(mrs_set_string_with_encoding(
            arena,
            text,
            b"raw".as_ptr(),
            3,
            b"ASCII-8BIT".as_ptr(),
            10
        ));
        assert_eq!(mrs_kind(arena, text), MrsKind::Bytes);
        assert!(mrs_set_string_with_encoding(
            arena,
            text,
            b"\x83A".as_ptr(),
            2,
            b"Shift_JIS".as_ptr(),
            9
        ));
        assert_eq!(name_of(arena, text), b"Shift_JIS");
        assert!(!mrs_set_string_with_encoding(
            arena,
            symbol,
            b"x".as_ptr(),
            1,
            b"UTF-8".as_ptr(),
            5
        ));
        assert_eq!(name_of(arena, symbol), b"EUC-JP");

        let custom = mrs_push_string_with_encoding(arena, b"x".as_ptr(), 1, b"Made-Up".as_ptr(), 7);
        let wrapped = mrs_push_user_marshal(arena, b"Wrap".as_ptr(), 4, custom);
        assert_eq!(name_of(arena, wrapped), b"Made-Up");
        let ascii_bytes = mrs_push_string_with_encoding(arena, b"x".as_ptr(), 1, b"ASCII-8BIT".as_ptr(), 10);
        assert_eq!(mrs_kind(arena, ascii_bytes), MrsKind::Bytes);

        // nothing else has an encoding
        assert!(!mrs_set_encoding(arena, one, 0));
        assert!(!mrs_set_encoding(arena, text, MRS_ENCODING_CUSTOM));
        assert!(!mrs_set_encoding_name(arena, text, null(), 0));
        mrs_arena_free(arena);
    }
}

#[test]
fn hash_default_and_bytes_content_can_be_replaced() {
    unsafe {
        let arena = &mut *mrs_arena_new();
        let key = mrs_push_symbol(arena, b"k".as_ptr(), 1);
        let one = mrs_push_fixnum(arena, 1);
        let two = mrs_push_fixnum(arena, 2);
        let hash = mrs_push_hash(arena, [key].as_ptr(), [one].as_ptr(), 1, two);
        assert!(mrs_set_hash_default(arena, hash, one));
        assert_eq!(mrs_hash_default(arena, hash), one);
        let no_default = mrs_push_hash(arena, [key].as_ptr(), [one].as_ptr(), 1, MRS_VALUE_ID_NONE);
        assert!(!mrs_set_hash_default(arena, no_default, one));

        let bytes = mrs_push_bytes(arena, b"ab".as_ptr(), 2);
        assert!(mrs_set_bytes_content(arena, bytes, b"xyz".as_ptr(), 3));
        assert!(!mrs_set_bytes_content(arena, one, b"x".as_ptr(), 1));
        let (mut ptr, mut len) = (null(), 0);
        assert!(mrs_as_bytes(arena, bytes, &raw mut ptr, &raw mut len));
        assert_eq!(slice::from_raw_parts(ptr, len), b"xyz");
        mrs_arena_free(arena);
    }
}

#[test]
fn nothing_is_allocated_that_could_not_be_freed() {
    unsafe {
        let arena = load_bytes(b"\x04\x08l+\x07\x01\x02\x03\x04");
        assert!(mrs_dump(arena, null_mut()).is_null());
        let mut ptr = null_mut();
        assert!(mrs_as_bignum_decimal(
            &*arena,
            mrs_root(&*arena),
            &raw mut ptr,
            null_mut()
        ));
        assert!(ptr.is_null());
        mrs_arena_free(arena);
    }
}

#[test]
fn version_is_a_c_string() {
    let version = unsafe { core::ffi::CStr::from_ptr(mrs_version()) };
    assert_eq!(version.to_str().unwrap(), env!("CARGO_PKG_VERSION"));
}

#[test]
fn hash_and_array_entries_are_read_and_replaced_by_index() {
    unsafe {
        let arena = &mut *mrs_arena_new();
        let key = mrs_push_symbol(arena, b"k".as_ptr(), 1);
        let one = mrs_push_fixnum(arena, 1);
        let two = mrs_push_fixnum(arena, 2);
        let hash = mrs_push_hash(arena, [key].as_ptr(), [one].as_ptr(), 1, MRS_VALUE_ID_NONE);
        assert_eq!(mrs_hash_key_at(arena, hash, 0), key);
        assert_eq!(mrs_hash_value_at(arena, hash, 0), one);
        assert_eq!(mrs_hash_key_at(arena, hash, 1), MRS_VALUE_ID_NONE);
        assert_eq!(mrs_hash_value_at(arena, hash, 1), MRS_VALUE_ID_NONE);

        assert!(mrs_set_hash_key(arena, hash, 0, two));
        assert!(mrs_set_hash_value(arena, hash, 0, key));
        assert_eq!(mrs_hash_key_at(arena, hash, 0), two);
        assert_eq!(mrs_hash_value_at(arena, hash, 0), key);
        assert!(!mrs_set_hash_value(arena, hash, 5, one));

        let items = [one, two];
        let array = mrs_push_array(arena, items.as_ptr(), 2);
        assert_eq!(mrs_array_get(arena, array, 1), two);
        assert_eq!(mrs_array_get(arena, array, 2), MRS_VALUE_ID_NONE);
        assert!(mrs_set_array_value(arena, array, 0, key));
        assert_eq!(mrs_array_get(arena, array, 0), key);
        assert!(!mrs_set_array_value(arena, array, 9, one));
        mrs_arena_free(arena);
    }
}

#[test]
fn floats_and_bignums_come_out_as_numbers_and_text() {
    unsafe {
        let arena = &mut *mrs_arena_new();
        let float = mrs_push_float_text(arena, b"1.5".as_ptr(), 3);
        let mut value = 0.0f64;
        assert!(mrs_as_f64(arena, float, &raw mut value));
        assert_eq!(value, 1.5);

        let magnitude = [0x01u8, 0x02];
        let big = mrs_push_bignum(arena, true, magnitude.as_ptr(), 2);
        let (mut negative, mut digits, mut digits_len) = (false, null(), 0);
        assert!(mrs_as_bignum_bytes(
            arena,
            big,
            &raw mut negative,
            &raw mut digits,
            &raw mut digits_len
        ));
        assert!(negative);
        assert_eq!(slice::from_raw_parts(digits, digits_len), magnitude);
        mrs_arena_free(arena);
    }
}

#[test]
fn regexps_paths_and_modules_are_read_back() {
    unsafe {
        let arena = &mut *mrs_arena_new();
        let regexp = mrs_push_regexp(arena, b"a+b".as_ptr(), 3, MRS_REGEXP_IGNORE_CASE, b"UTF-8".as_ptr(), 5);
        let (mut source, mut source_len, mut options) = (null(), 0, 0u8);
        assert!(mrs_as_regexp(
            arena,
            regexp,
            &raw mut source,
            &raw mut source_len,
            &raw mut options
        ));
        assert_eq!(slice::from_raw_parts(source, source_len), b"a+b");
        assert_eq!(options, MRS_REGEXP_IGNORE_CASE);

        let class = mrs_push_class(arena, b"Foo::Bar".as_ptr(), 8);
        assert_eq!(mrs_kind(arena, class), MrsKind::Class);
        let (mut path, mut path_len) = (null(), 0);
        assert!(mrs_as_path(arena, class, &raw mut path, &raw mut path_len));
        assert_eq!(slice::from_raw_parts(path, path_len), b"Foo::Bar");

        let module = mrs_push_module(arena, b"Mod".as_ptr(), 3, false);
        assert_eq!(mrs_kind(arena, module), MrsKind::Module);
        assert!(mrs_as_path(arena, module, &raw mut path, &raw mut path_len));
        assert_eq!(slice::from_raw_parts(path, path_len), b"Mod");
        mrs_arena_free(arena);
    }
}

#[test]
fn object_members_extensions_and_extra_ivars_are_listed() {
    unsafe {
        let arena = &mut *mrs_arena_new();
        let text = mrs_push_string(arena, b"hi".as_ptr(), 2);
        let member = MrsMember {
            name: b"@a".as_ptr(),
            name_len: 2,
            value: text,
        };
        let object = mrs_push_object(arena, b"Foo".as_ptr(), 3, &raw const member, 1);
        assert_eq!(mrs_members_len(arena, object), 1);
        assert_eq!(mrs_member_value_at(arena, object, 0), text);
        assert_eq!(mrs_member_get(arena, object, b"a".as_ptr(), 1), text);
        assert_eq!(mrs_member_get(arena, object, b"missing".as_ptr(), 7), MRS_VALUE_ID_NONE);
        let (mut name, mut name_len) = (null(), 0);
        assert!(mrs_member_name_at(arena, object, 0, &raw mut name, &raw mut name_len));
        assert_eq!(slice::from_raw_parts(name, name_len), b"@a");
        assert!(!mrs_member_name_at(arena, object, 4, &raw mut name, &raw mut name_len));

        let (mut class, mut class_len) = (null(), 0);
        assert!(mrs_class_name(arena, object, &raw mut class, &raw mut class_len));
        assert_eq!(slice::from_raw_parts(class, class_len), b"Foo");

        assert!(mrs_push_extension(arena, object, b"M".as_ptr(), 1));
        assert_eq!(mrs_extension_count(arena, object), 1);
        let (mut module, mut module_len) = (null(), 0);
        assert!(mrs_extension_at(arena, object, 0, &raw mut module, &raw mut module_len));
        assert_eq!(slice::from_raw_parts(module, module_len), b"M");

        // An array with one instance variable, `@z => 1`. On an object such a variable is a member instead.
        let loaded = load_bytes(b"\x04\x08I[\x00\x06:\x07@zi\x06");
        let root = mrs_root(&*loaded);
        assert_eq!(mrs_extra_ivar_count(&*loaded, root), 1);
        let (mut ivar, mut ivar_len) = (null(), 0);
        assert!(mrs_extra_ivar_name_at(
            &*loaded,
            root,
            0,
            &raw mut ivar,
            &raw mut ivar_len
        ));
        assert_eq!(slice::from_raw_parts(ivar, ivar_len), b"@z");
        let mut value = 0i64;
        assert!(mrs_as_i64(
            &*loaded,
            mrs_extra_ivar_value_at(&*loaded, root, 0),
            &raw mut value
        ));
        assert_eq!(value, 1);
        mrs_arena_free(loaded);
        mrs_arena_free(arena);
    }
}

#[test]
fn nil_bools_structs_and_data_are_built_and_flagged() {
    unsafe {
        let arena = &mut *mrs_arena_new();
        let nil = mrs_push_nil(arena);
        let yes = mrs_push_bool(arena, true);
        let no = mrs_push_bool(arena, false);
        assert_eq!(mrs_kind(arena, nil), MrsKind::Nil);
        assert_eq!(mrs_kind(arena, yes), MrsKind::True);
        assert_eq!(mrs_kind(arena, no), MrsKind::False);

        let member = MrsMember {
            name: b"@a".as_ptr(),
            name_len: 2,
            value: yes,
        };
        let point = mrs_push_struct(arena, b"Point".as_ptr(), 5, &raw const member, 1);
        assert_eq!(mrs_kind(arena, point), MrsKind::Struct);
        assert_eq!(mrs_member_get(arena, point, b"a".as_ptr(), 1), yes);

        let text = mrs_push_string(arena, b"x".as_ptr(), 1);
        let blob = mrs_push_data(arena, b"Blob".as_ptr(), 4, text);
        assert_ne!(blob, MRS_VALUE_ID_NONE);
        assert_ne!(mrs_flags(arena, blob) & MRS_FLAG_DATA, 0);
        mrs_arena_free(arena);
    }
}

#[test]
fn user_defined_and_user_class_can_be_set_and_cleared() {
    unsafe {
        let arena = &mut *mrs_arena_new();
        let bytes = mrs_push_bytes(arena, b"ab".as_ptr(), 2);
        let one = mrs_push_fixnum(arena, 1);
        let array = mrs_push_array(arena, [one].as_ptr(), 1);

        assert!(mrs_set_user_defined(arena, bytes, b"Dumped".as_ptr(), 6));
        assert_ne!(mrs_flags(arena, bytes) & MRS_FLAG_USER_DEFINED, 0);
        assert!(!mrs_set_user_defined(arena, one, b"Dumped".as_ptr(), 6));

        assert!(mrs_set_user_class(arena, array, b"MyArray".as_ptr(), 7));
        assert!(mrs_clear_user_class(arena, array));
        assert_eq!(mrs_flags(arena, array) & MRS_FLAG_USER_CLASS, 0);

        assert!(mrs_set_fixnum_value(arena, one, 9));
        let mut value = 0i64;
        assert!(mrs_as_i64(arena, one, &raw mut value));
        assert_eq!(value, 9);
        assert!(!mrs_set_fixnum_value(arena, array, 9));
        mrs_arena_free(arena);
    }
}

#[test]
fn malformed_streams_report_each_reason() {
    let cases: [(&[u8], MrsError); 8] = [
        (b"\x04\x08", MrsError::UnexpectedEof),
        (b"\x04\x08[\x07", MrsError::LengthOverflow),
        (b"\x04\x08X", MrsError::InvalidTag),
        (b"\x04\x08;\x00", MrsError::UnknownSymbolLink),
        (b"\x04\x08@\x06", MrsError::UnknownObjectLink),
        (b"\x04\x08[\xf6", MrsError::NegativeLength),
        (b"\x04\x08c\x00", MrsError::EmptyName),
        (b"\x04\x080x", MrsError::TrailingData),
    ];

    for (bytes, code) in cases {
        let mut error = NO_ERROR;
        unsafe {
            assert!(mrs_load_ex(bytes.as_ptr(), bytes.len(), &raw mut error).is_null());
        }
        assert_eq!(error.code, code, "{bytes:?}");
    }
}

#[test]
fn load_functions_report_through_their_out_parameters_and_frees_accept_null() {
    let mut code = NO_ERROR.code;
    unsafe {
        assert!(mrs_load(b"x".as_ptr(), 1, &raw mut code).is_null());
    }
    assert_eq!(code, MrsError::InvalidHeader);

    let mut error = NO_ERROR;
    unsafe {
        assert!(mrs_load_many(b"x".as_ptr(), 1, &raw mut error).is_null());
    }
    assert_eq!(error.code, MrsError::InvalidHeader);
    unsafe {
        assert!(mrs_load_many(b"x".as_ptr(), 1, null_mut()).is_null());
    }

    unsafe {
        mrs_arena_list_free(null_mut());
    }
    unsafe {
        mrs_arena_free(null_mut());
    }
    unsafe {
        mrs_buffer_free(null_mut(), 0);
    }
}

#[test]
fn every_kind_the_builders_make_is_reported() {
    unsafe {
        let arena = &mut *mrs_arena_new();
        let nil = mrs_push_nil(arena);
        let yes = mrs_push_bool(arena, true);
        let one = mrs_push_fixnum(arena, 1);
        let big = mrs_push_bignum(arena, false, [1u8; 9].as_ptr(), 9);
        let float = mrs_push_float_text(arena, b"1.5".as_ptr(), 3);
        let bytes = mrs_push_bytes(arena, b"b".as_ptr(), 1);
        let text = mrs_push_string(arena, b"s".as_ptr(), 1);
        let symbol = mrs_push_symbol(arena, b"y".as_ptr(), 1);
        let regexp = mrs_push_regexp(arena, b"r".as_ptr(), 1, 0, null(), 0);
        let array = mrs_push_array(arena, [one].as_ptr(), 1);
        let hash = mrs_push_hash(arena, [symbol].as_ptr(), [one].as_ptr(), 1, MRS_VALUE_ID_NONE);
        let class = mrs_push_class(arena, b"Foo".as_ptr(), 3);
        let module = mrs_push_module(arena, b"M".as_ptr(), 1, false);
        let member = MrsMember {
            name: b"@a".as_ptr(),
            name_len: 2,
            value: one,
        };
        let object = mrs_push_object(arena, b"Foo".as_ptr(), 3, &raw const member, 1);
        let structure = mrs_push_struct(arena, b"S".as_ptr(), 1, &raw const member, 1);

        for (id, kind) in [
            (nil, MrsKind::Nil),
            (yes, MrsKind::True),
            (one, MrsKind::Fixnum),
            (big, MrsKind::Bignum),
            (float, MrsKind::Float),
            (bytes, MrsKind::Bytes),
            (text, MrsKind::Str),
            (symbol, MrsKind::Symbol),
            (regexp, MrsKind::Regexp),
            (array, MrsKind::Array),
            (hash, MrsKind::Hash),
            (class, MrsKind::Class),
            (module, MrsKind::Module),
            (object, MrsKind::Object),
            (structure, MrsKind::Struct),
        ] {
            assert_eq!(mrs_kind(arena, id), kind, "{kind:?}");
        }
        assert_eq!(mrs_kind(arena, 123_456), MrsKind::Invalid);
        mrs_arena_free(arena);
    }
}

#[test]
fn accessors_refuse_other_kinds_and_ids_outside_the_arena() {
    unsafe {
        let arena = &mut *mrs_arena_new();
        let one = mrs_push_fixnum(arena, 1);
        let (mut ptr, mut len) = (null(), 0usize);
        let (mut options, mut encoding, mut negative) = (0u8, 0u8, false);
        let mut decimal = null_mut();

        for id in [one, MRS_VALUE_ID_NONE, 123_456] {
            assert!(!mrs_class_name(arena, id, &raw mut ptr, &raw mut len));
            assert!(!mrs_as_path(arena, id, &raw mut ptr, &raw mut len));
            assert!(!mrs_as_regexp(arena, id, &raw mut ptr, &raw mut len, &raw mut options));
            assert!(!mrs_encoding_name(arena, id, &raw mut ptr, &raw mut len));
            assert!(!mrs_encoding_id(arena, id, &raw mut encoding));
            assert!(!mrs_as_bignum_decimal(arena, id, &raw mut decimal, &raw mut len));
            assert!(!mrs_as_bignum_bytes(
                arena,
                id,
                &raw mut negative,
                &raw mut ptr,
                &raw mut len
            ));
            assert!(!mrs_as_bytes(arena, id, &raw mut ptr, &raw mut len));
            assert!(!mrs_member_name_at(arena, id, 0, &raw mut ptr, &raw mut len));
            assert!(!mrs_extension_at(arena, id, 0, &raw mut ptr, &raw mut len));
            assert!(!mrs_extra_ivar_name_at(arena, id, 0, &raw mut ptr, &raw mut len));
            assert_eq!(mrs_extension_count(arena, id), 0);
            assert_eq!(mrs_extra_ivar_count(arena, id), 0);
            assert_eq!(mrs_members_len(arena, id), 0);
            assert_eq!(mrs_array_len(arena, id), 0);
            assert_eq!(mrs_hash_len(arena, id), 0);
            assert_eq!(mrs_array_get(arena, id, 0), MRS_VALUE_ID_NONE);
            assert_eq!(mrs_hash_default(arena, id), MRS_VALUE_ID_NONE);
            assert_eq!(mrs_hash_get_symbol(arena, id, null(), 0), MRS_VALUE_ID_NONE);
            assert_eq!(mrs_hash_key_at(arena, id, 0), MRS_VALUE_ID_NONE);
            assert_eq!(mrs_hash_value_at(arena, id, 0), MRS_VALUE_ID_NONE);
            assert_eq!(mrs_member_value_at(arena, id, 0), MRS_VALUE_ID_NONE);
            assert_eq!(mrs_member_get(arena, id, b"a".as_ptr(), 1), MRS_VALUE_ID_NONE);
            assert_eq!(mrs_extra_ivar_value_at(arena, id, 0), MRS_VALUE_ID_NONE);
            assert_eq!(mrs_body(arena, id), MRS_VALUE_ID_NONE);
            assert_eq!(mrs_flags(arena, id), 0);

            assert!(!mrs_set_string_text(arena, id, b"x".as_ptr(), 1));
            assert!(!mrs_set_string_content(arena, id, b"x".as_ptr(), 1));
            assert!(!mrs_set_bytes_content(arena, id, b"x".as_ptr(), 1));
            assert!(!mrs_set_string_with_encoding(
                arena,
                id,
                b"x".as_ptr(),
                1,
                b"UTF-8".as_ptr(),
                5
            ));
            assert!(!mrs_set_encoding(arena, id, 1));
            assert!(!mrs_set_encoding_name(arena, id, b"UTF-8".as_ptr(), 5));
            assert!(!mrs_set_user_class(arena, id, b"Foo".as_ptr(), 3));
            assert!(!mrs_set_user_defined(arena, id, b"Foo".as_ptr(), 3));
            assert!(!mrs_clear_user_class(arena, id));
            assert!(!mrs_push_extension(arena, id, b"M".as_ptr(), 1));
            assert!(!mrs_push_extra_ivar(arena, id, b"@z".as_ptr(), 2, one));
            assert!(!mrs_set_member_value(arena, id, b"a".as_ptr(), 1, one));
            assert!(!mrs_set_array_value(arena, id, 0, one));
            assert!(!mrs_set_hash_key(arena, id, 0, one));
            assert!(!mrs_set_hash_default(arena, id, one));
        }

        for bogus in [MRS_VALUE_ID_NONE, 123_456] {
            assert_eq!(mrs_kind(arena, bogus), MrsKind::Invalid);
        }

        let array = mrs_push_array(arena, [one].as_ptr(), 1);
        let hash = mrs_push_hash(arena, [one].as_ptr(), [one].as_ptr(), 1, MRS_VALUE_ID_NONE);
        let member = MrsMember {
            name: b"@a".as_ptr(),
            name_len: 2,
            value: one,
        };
        let object = mrs_push_object(arena, b"Foo".as_ptr(), 3, &raw const member, 1);
        assert_eq!(mrs_array_len(arena, hash), 0);
        assert_eq!(mrs_array_len(arena, object), 0);
        assert_eq!(mrs_hash_len(arena, array), 0);
        assert_eq!(mrs_hash_len(arena, object), 0);
        assert_eq!(mrs_members_len(arena, array), 0);
        assert_eq!(mrs_members_len(arena, hash), 0);

        assert!(!mrs_set_root(arena, MRS_VALUE_ID_NONE));
        mrs_arena_free(arena);
    }
}

#[test]
fn builders_refuse_empty_encodings_and_null_arguments() {
    unsafe {
        let arena = &mut *mrs_arena_new();
        let one = mrs_push_fixnum(arena, 1);
        let symbol = mrs_push_symbol(arena, b"k".as_ptr(), 1);

        assert_eq!(
            mrs_push_string_with_encoding(arena, b"x".as_ptr(), 1, b"".as_ptr(), 0),
            MRS_VALUE_ID_NONE
        );
        // A length past the limit is refused before the pointer is read, so `NULL` is safe to pass with it.
        assert_eq!(
            mrs_push_string_with_encoding(arena, null(), usize::MAX, b"UTF-8".as_ptr(), 5),
            MRS_VALUE_ID_NONE
        );
        assert_eq!(
            mrs_push_symbol_with_encoding(arena, b"k".as_ptr(), 1, b"".as_ptr(), 0),
            MRS_VALUE_ID_NONE
        );
        assert_eq!(
            mrs_push_regexp(arena, null(), usize::MAX, 0, null(), 0),
            MRS_VALUE_ID_NONE
        );
        assert_eq!(
            mrs_push_hash(arena, [symbol].as_ptr(), [one].as_ptr(), usize::MAX, MRS_VALUE_ID_NONE),
            MRS_VALUE_ID_NONE
        );

        let member = MrsMember {
            name: b"@a".as_ptr(),
            name_len: 2,
            value: one,
        };
        assert_eq!(
            mrs_push_object(arena, null(), usize::MAX, &raw const member, 1),
            MRS_VALUE_ID_NONE
        );
        assert_eq!(
            mrs_push_object(arena, b"Foo".as_ptr(), 3, null(), usize::MAX),
            MRS_VALUE_ID_NONE
        );
        assert_eq!(
            mrs_push_struct(arena, b"S".as_ptr(), 1, null(), usize::MAX),
            MRS_VALUE_ID_NONE
        );

        assert!(!mrs_set_string_with_encoding(
            arena,
            symbol,
            b"x".as_ptr(),
            1,
            b"".as_ptr(),
            0
        ));
        assert!(!mrs_as_bool(arena, one, &mut false));
        assert!(!mrs_as_i64(arena, symbol, &mut 0));
        assert!(!mrs_as_f64(arena, one, &mut 0.0));

        let yes = mrs_push_bool(arena, true);
        let mut flag = false;
        assert!(mrs_as_bool(arena, yes, &raw mut flag));
        assert!(flag);
        mrs_arena_free(arena);
    }
}

#[test]
fn hash_symbol_lookup_finds_the_value_for_a_symbol_key() {
    unsafe {
        let arena = &mut *mrs_arena_new();
        let key = mrs_push_symbol(arena, b"k".as_ptr(), 1);
        let one = mrs_push_fixnum(arena, 1);
        let hash = mrs_push_hash(arena, [key].as_ptr(), [one].as_ptr(), 1, MRS_VALUE_ID_NONE);

        assert_eq!(mrs_hash_get_symbol(arena, hash, b"k".as_ptr(), 1), one);
        assert_eq!(mrs_hash_get_symbol(arena, hash, b"z".as_ptr(), 1), MRS_VALUE_ID_NONE);
        mrs_arena_free(arena);
    }
}

#[test]
fn a_symbol_encoding_that_is_not_a_string_is_unsupported() {
    // A symbol whose `E` ivar is an integer rather than `true`, `false` or a string.
    let bytes = b"\x04\x08I:\x06a\x06:\x06Ei\x06";
    let mut error = NO_ERROR;
    unsafe {
        assert!(mrs_load_ex(bytes.as_ptr(), bytes.len(), &raw mut error).is_null());
    }
    assert_eq!(error.code, MrsError::Unsupported);
}

#[test]
fn incomplete_allocator_registration_keeps_the_system_allocator() {
    unsafe {
        assert!(!mrs_set_allocator(None, None));
        mrs_set_panic_handler(None);
        let arena = load_bytes(b"\x04\x08i\x06");
        assert_eq!(dump_bytes(arena), b"\x04\x08i\x06");
        mrs_arena_free(arena);
    }
}

#[test]
fn load_as_and_load_many_as_accept_or_reject_by_version() {
    unsafe {
        let mut error = NO_ERROR;
        let extended = b"\x04\x08e:\x08Ext0";
        assert!(mrs_load_ex(extended.as_ptr(), extended.len(), &raw mut error).is_null());
        let arena = mrs_load_as(
            extended.as_ptr(),
            extended.len(),
            MrsRubyVersion::V4_0 as u32,
            &raw mut error,
        );
        assert!(!arena.is_null());
        mrs_arena_free(arena);
        assert!(mrs_load_as(extended.as_ptr(), extended.len(), 99, &raw mut error).is_null());
        assert_eq!(error.code, MrsError::Unsupported);
        assert!(mrs_load_many_as(extended.as_ptr(), extended.len(), 99, &raw mut error).is_null());
        let list = mrs_load_many_as(
            extended.as_ptr(),
            extended.len(),
            MrsRubyVersion::V1_8_1 as u32,
            &raw mut error,
        );
        assert_eq!(mrs_arena_list_len(&*list), 1);
        mrs_arena_list_free(list);
    }
}

#[test]
fn arena_new_as_and_convert_to_rewrite_versioned_floats() {
    unsafe {
        assert!(mrs_arena_new_as(99).is_null());
        let arena = &mut *mrs_arena_new_as(MrsRubyVersion::V1_8_7 as u32);
        let float = mrs_push_f64(arena, 100.0);
        assert!(mrs_set_root(arena, float));
        assert_eq!(ValueRef::new(&arena.0, arena.0.root()).as_float_text().unwrap(), b"100");
        let (mut value, mut reason, mut reason_len) = (0, core::ptr::null(), 0);
        let to = MrsRubyVersion::V4_0 as u32;
        assert!(mrs_convert_to(
            arena,
            to,
            core::ptr::null(),
            0,
            &raw mut value,
            &raw mut reason,
            &raw mut reason_len
        ));
        assert_eq!(ValueRef::new(&arena.0, arena.0.root()).as_float_text().unwrap(), b"1e2");
        assert!(!mrs_convert_to(
            arena,
            99,
            core::ptr::null(),
            0,
            &raw mut value,
            &raw mut reason,
            &raw mut reason_len
        ));
        assert_eq!(value, MRS_VALUE_ID_NONE);
        assert_eq!(bytes_arg(reason, reason_len), Some(&b"unknown Ruby version"[..]));
        mrs_arena_free(arena);
    }
}

#[test]
fn load_accepts_null_out_error() {
    unsafe {
        let ok = mrs_load(b"\x04\x080".as_ptr(), 3, null_mut());
        assert!(!ok.is_null());
        mrs_arena_free(ok);
    }
}

#[test]
fn convert_to_reports_conversion_and_encoding_len_errors() {
    unsafe {
        let arena = &mut *mrs_arena_new_as(MrsRubyVersion::V4_0 as u32);
        let (mut value, mut reason, mut reason_len) = (0, core::ptr::null(), 0);
        let empty_sym = mrs_push_symbol(arena, null(), 0);
        assert!(mrs_set_root(arena, empty_sym));
        assert!(!mrs_convert_to(
            arena,
            MrsRubyVersion::V1_8_7 as u32,
            null(),
            0,
            &raw mut value,
            &raw mut reason,
            &raw mut reason_len
        ));
        assert_eq!(value, empty_sym);
        assert!(!bytes_arg(reason, reason_len).unwrap().is_empty());

        assert!(!mrs_convert_to(
            arena,
            MrsRubyVersion::V2_7 as u32,
            b"x".as_ptr(),
            isize::MAX as usize + 1,
            &raw mut value,
            &raw mut reason,
            &raw mut reason_len
        ));
        assert_eq!(value, MRS_VALUE_ID_NONE);
        assert_eq!(bytes_arg(reason, reason_len), Some(&b"encoding name too long"[..]));
        mrs_arena_free(arena);
    }
}

#[test]
fn set_compare_by_identity_marks_hash_and_rejects_non_hash() {
    unsafe {
        let v4 = &mut *mrs_arena_new();
        let hash = mrs_push_hash(v4, null(), null(), 0, MRS_VALUE_ID_NONE);
        assert!(mrs_set_compare_by_identity(v4, hash));
        assert_ne!(mrs_flags(v4, hash) & MRS_FLAG_USER_CLASS, 0);
        let (mut class_ptr, mut class_len) = (null(), 0);
        assert!(mrs_class_name(v4, hash, &raw mut class_ptr, &raw mut class_len));
        assert_eq!(bytes_arg(class_ptr, class_len), Some(&b"Hash"[..]));
        assert!(mrs_set_root(v4, hash));
        assert_eq!(dump_bytes(v4), b"\x04\x08C:\x09Hash{\x00");

        let fix = mrs_push_fixnum(v4, 1);
        assert!(!mrs_set_compare_by_identity(v4, fix));
        mrs_arena_free(v4);
    }
}

#[test]
fn set_string_with_encoding_updates_kind_bytes_and_encoding() {
    unsafe {
        let v4 = &mut *mrs_arena_new();
        let hash = mrs_push_hash(v4, null(), null(), 0, MRS_VALUE_ID_NONE);
        let bytes_val = mrs_push_bytes(v4, b"a".as_ptr(), 1);
        assert!(mrs_set_string_with_encoding(
            v4,
            bytes_val,
            b"b".as_ptr(),
            1,
            b"ASCII-8BIT".as_ptr(),
            10
        ));
        assert_eq!(mrs_kind(v4, bytes_val), MrsKind::Bytes);
        let (mut ptr, mut len) = (null(), 0);
        assert!(mrs_as_bytes(v4, bytes_val, &raw mut ptr, &raw mut len));
        assert_eq!(bytes_arg(ptr, len), Some(&b"b"[..]));

        assert!(mrs_set_string_with_encoding(
            v4,
            bytes_val,
            b"c".as_ptr(),
            1,
            b"UTF-8".as_ptr(),
            5
        ));
        assert_eq!(mrs_kind(v4, bytes_val), MrsKind::Str);
        assert!(mrs_as_bytes(v4, bytes_val, &raw mut ptr, &raw mut len));
        assert_eq!(bytes_arg(ptr, len), Some(&b"c"[..]));
        assert!(mrs_encoding_name(v4, bytes_val, &raw mut ptr, &raw mut len));
        assert_eq!(bytes_arg(ptr, len), Some(&b"UTF-8"[..]));

        assert!(!mrs_set_string_with_encoding(
            v4,
            bytes_val,
            b"c".as_ptr(),
            1,
            null(),
            0
        ));
        assert!(!mrs_set_string_with_encoding(
            v4,
            hash,
            b"c".as_ptr(),
            1,
            b"UTF-8".as_ptr(),
            5
        ));
        mrs_arena_free(v4);
    }
}

#[test]
fn set_mantissa_bytes_controls_dumped_float_mantissa() {
    unsafe {
        let v192 = &mut *mrs_arena_new_as(MrsRubyVersion::V1_9_2 as u32);
        let float = mrs_push_f64(v192, 0.3);
        assert!(mrs_set_root(v192, float));
        let with_tail = dump_bytes(v192);

        assert!(mrs_set_mantissa_bytes(v192, MRS_MANTISSA_NEVER));
        let never = dump_bytes(v192);
        assert_ne!(never, with_tail);
        assert!(!never.contains(&0));

        assert!(mrs_set_mantissa_bytes(v192, MRS_MANTISSA_ALWAYS));
        assert_eq!(dump_bytes(v192), with_tail);

        assert!(mrs_set_mantissa_bytes(v192, MRS_MANTISSA_KEEP));
        assert_eq!(dump_bytes(v192), with_tail);
        assert!(!mrs_set_mantissa_bytes(v192, 99));
        mrs_arena_free(v192);
    }
}

#[test]
fn tokens_read_and_write_back() {
    let input = b"\x04\x08[\x07i\x06:\x06a";
    let mut buffer = [0; 16];
    let mut writer = MrsWriter {
        data: buffer.as_mut_ptr(),
        capacity: buffer.len(),
        len: 0,
    };
    unsafe {
        let reader = mrs_reader_new(input.as_ptr(), input.len(), core::ptr::null_mut());
        let mut token = core::mem::MaybeUninit::<MrsToken>::uninit();
        assert!(mrs_reader_next(reader, token.as_mut_ptr()));
        assert!(mrs_write_header(&raw mut writer));
        assert!(mrs_write_array_header(&raw mut writer, token.assume_init().count));
        assert!(mrs_reader_next(reader, token.as_mut_ptr()));
        assert!(mrs_write_fixnum(&raw mut writer, token.assume_init().value));
        assert!(mrs_reader_next(reader, token.as_mut_ptr()));
        let symbol = token.assume_init();
        assert!(mrs_write_symbol(&raw mut writer, symbol.data, symbol.data_len));
        assert!(!mrs_reader_next(reader, token.as_mut_ptr()));
        assert_eq!(mrs_reader_error(reader), MrsError::UnexpectedEof);
        mrs_reader_free(reader);

        let len = writer.len;
        assert!(!mrs_write_string(&raw mut writer, input.as_ptr(), input.len()));
        assert_eq!(writer.len, len);
    }
    assert_eq!(&buffer[..writer.len], input);
}

#[test]
fn null_handles_and_oversized_token_lengths_are_rejected() {
    let mut err = NO_ERROR;
    let mut len = 0usize;
    let mut buf = [0u8; 16];
    let mut writer = MrsWriter {
        data: buf.as_mut_ptr(),
        capacity: buf.len(),
        len: 0,
    };
    unsafe {
        assert!(mrs_load_ex(null(), 1, &raw mut err).is_null());
        assert_eq!(err.code, MrsError::InvalidHeader);
        assert!(mrs_load_ex(buf.as_ptr(), i32::MAX as usize + 1, &raw mut err).is_null());
        assert_eq!(err.code, MrsError::LengthOverflow);
        assert!(mrs_dump(null(), &raw mut len).is_null());
        assert_eq!(mrs_root(null()), MRS_VALUE_ID_NONE);
        assert_eq!(mrs_kind(null(), 0), MrsKind::Invalid);
        assert_eq!(mrs_arena_list_len(null()), 0);
        assert!(mrs_arena_list_take(null_mut(), 0).is_null());
        assert!(!mrs_write_len(&raw mut writer, 0x8000_0000));
        assert!(!mrs_write_array_header(&raw mut writer, 0x8000_0000));
        assert!(!mrs_write_hash_header(&raw mut writer, 0x8000_0000, false));
        assert!(!mrs_write_symbol_link(&raw mut writer, 0x8000_0000));
        assert!(!mrs_write_object_link(&raw mut writer, 0x8000_0000));
        assert!(!mrs_write_string(&raw mut writer, null(), 1));
        assert!(!mrs_write_bignum(&raw mut writer, false, null(), 1));
        assert_eq!(writer.len, 0);
        let mut rerr = MrsError::Ok;
        assert!(mrs_reader_new(null(), 1, &raw mut rerr).is_null());
        assert_eq!(rerr, MrsError::InvalidHeader);
    }
}
