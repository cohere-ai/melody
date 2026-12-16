use crate::ffi_str::MelodyStr;
use std::ffi::CStr;
use std::path::PathBuf;
use std::ptr;
use tokenizers::tokenizer::{Encoding, Tokenizer};

/// Configuration options for tokenizer initialization.
///
/// Controls how the tokenizer handles special tokens during encoding.
#[repr(C)]
pub struct TokenizerOptions {
    encode_special_tokens: bool,
}

/// C-compatible buffer containing tokenization results, returned by
/// `encode_with_len`.
///
/// Token strings are length-delimited `MelodyStr`s, so they may contain NUL.
/// Every array holds `len` entries, except `offsets`, which holds `2 * len`
/// (start, end) pairs. Free it with `free_buffer_with_len`.
#[repr(C)]
pub struct Buffer {
    ids: *mut u32,
    type_ids: *mut u32,
    special_tokens_mask: *mut u32,
    attention_mask: *mut u32,
    tokens: *mut MelodyStr,
    offsets: *mut usize,
    len: usize,
}

/// Creates a tokenizer from a byte array.
///
/// Loads a tokenizer from serialized bytes (typically a JSON configuration).
///
/// # Arguments
///
/// * `bytes` - Pointer to the byte array containing the tokenizer configuration
/// * `len` - Length of the byte array
/// * `opts` - Tokenizer options controlling special token handling
///
/// # Returns
///
/// Pointer to the created `Tokenizer` instance. Must be freed with `free_tokenizer`.
///
/// # Safety
///
/// - `bytes` must point to valid memory of at least `len` bytes
/// - The returned pointer must be freed with `free_tokenizer`
/// - Panics if the bytes don't contain a valid tokenizer configuration
#[allow(clippy::missing_panics_doc, clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn from_bytes(
    bytes: *const u8,
    len: u32,
    opts: &TokenizerOptions,
) -> *mut Tokenizer {
    let bytes_slice = unsafe { std::slice::from_raw_parts(bytes, len as usize) };
    let mut tokenizer = Tokenizer::from_bytes(bytes_slice).expect("failed to create tokenizer");
    tokenizer.set_encode_special_tokens(opts.encode_special_tokens);
    Box::into_raw(Box::new(tokenizer))
}

/// TODO merge with `from_bytes` and pass truncation params as an argument to `TokenizerOptions`
#[allow(clippy::missing_panics_doc, clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn from_bytes_with_truncation(
    bytes: *const u8,
    len: u32,
    max_len: usize,
    dir: u8,
) -> *mut Tokenizer {
    let bytes_slice = unsafe { std::slice::from_raw_parts(bytes, len as usize) };
    let tokenizer: Tokenizer = Tokenizer::from_bytes(bytes_slice)
        .expect("failed to create tokenizer")
        .with_truncation(Some(tokenizers::tokenizer::TruncationParams {
            max_length: max_len,
            direction: match dir {
                0 => tokenizers::tokenizer::TruncationDirection::Left,
                1 => tokenizers::tokenizer::TruncationDirection::Right,
                _ => panic!("invalid truncation direction"),
            },
            ..Default::default()
        }))
        .unwrap()
        .to_owned()
        .into();
    Box::into_raw(Box::new(tokenizer))
}

/// Creates a tokenizer from a file path.
///
/// Loads a tokenizer from a JSON configuration file.
///
/// # Arguments
///
/// * `config` - Null-terminated C string containing the file path
///
/// # Returns
///
/// Pointer to the created `Tokenizer` instance, or null if loading fails.
/// Must be freed with `free_tokenizer`.
///
/// # Safety
///
/// - `config` must be a valid null-terminated C string
/// - The returned pointer must be freed with `free_tokenizer`
#[allow(clippy::missing_panics_doc, clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn from_file(config: *const libc::c_char) -> *mut libc::c_void {
    let config_cstr = unsafe { CStr::from_ptr(config) };
    let config = config_cstr.to_str().unwrap();
    let config = PathBuf::from(config);
    match Tokenizer::from_file(config) {
        Ok(tokenizer) => {
            let ptr = Box::into_raw(Box::new(tokenizer));
            ptr.cast()
        }
        Err(_) => ptr::null_mut(),
    }
}

/// Options controlling what information is returned from encoding.
///
/// Determines which fields in the returned `Buffer` will be populated.
#[repr(C)]
pub struct EncodeOptions {
    add_special_tokens: bool,

    return_type_ids: bool,
    return_tokens: bool,
    return_special_tokens_mask: bool,
    return_attention_mask: bool,
    return_offsets: bool,
}

unsafe fn tokenizer_ref<'a>(ptr: *mut libc::c_void) -> &'a Tokenizer {
    unsafe { ptr.cast::<Tokenizer>().as_ref() }.expect("failed to cast tokenizer")
}

/// Moves `values` to the heap as a C array; an empty vector gives null, never
/// a dangling address such as 0x4 that would abort the Go runtime.
fn into_raw_array<T>(values: Vec<T>) -> *mut T {
    if values.is_empty() {
        ptr::null_mut()
    } else {
        Box::into_raw(values.into_boxed_slice()).cast::<T>()
    }
}

/// # Safety
///
/// `array` must be null or come from `into_raw_array` with exactly `len`
/// elements, and must not be used afterwards.
unsafe fn free_raw_array<T>(array: *mut T, len: usize) -> Vec<T> {
    if array.is_null() {
        return Vec::new();
    }
    unsafe { Box::from_raw(ptr::slice_from_raw_parts_mut(array, len)) }.into_vec()
}

impl Buffer {
    fn empty() -> Self {
        Buffer {
            ids: ptr::null_mut(),
            type_ids: ptr::null_mut(),
            special_tokens_mask: ptr::null_mut(),
            attention_mask: ptr::null_mut(),
            tokens: ptr::null_mut(),
            offsets: ptr::null_mut(),
            len: 0,
        }
    }

    fn new(encoding: &Encoding, options: &EncodeOptions) -> Self {
        let optional = |enabled: bool, values: &[u32]| {
            if enabled {
                into_raw_array(values.to_vec())
            } else {
                ptr::null_mut()
            }
        };
        let tokens = if options.return_tokens {
            into_raw_array(
                encoding
                    .get_tokens()
                    .iter()
                    .cloned()
                    .map(MelodyStr::from_string)
                    .collect(),
            )
        } else {
            ptr::null_mut()
        };
        let offsets = if options.return_offsets {
            into_raw_array(
                encoding
                    .get_offsets()
                    .iter()
                    .flat_map(|&(start, end)| [start, end])
                    .collect(),
            )
        } else {
            ptr::null_mut()
        };
        Buffer {
            ids: into_raw_array(encoding.get_ids().to_vec()),
            type_ids: optional(options.return_type_ids, encoding.get_type_ids()),
            special_tokens_mask: optional(
                options.return_special_tokens_mask,
                encoding.get_special_tokens_mask(),
            ),
            attention_mask: optional(options.return_attention_mask, encoding.get_attention_mask()),
            tokens,
            offsets,
            len: encoding.len(),
        }
    }
}

/// Encodes a length-delimited string into token IDs.
///
/// The whole of `message` is encoded, including NUL bytes.
/// An absent or empty `message` is encoded as `""`. If `message` is not valid
/// UTF-8, an empty buffer is returned (all pointers null, `len` 0).
///
/// # Arguments
///
/// * `ptr` - Pointer to a `Tokenizer` instance
/// * `message` - Text to encode; borrowed for the duration of the call
/// * `options` - Options controlling which arrays are populated
///
/// # Returns
///
/// A `Buffer` containing the encoding results. Must be freed with
/// `free_buffer_with_len`.
///
/// # Safety
///
/// - `ptr` must be a valid `Tokenizer` pointer
/// - `message` must satisfy the requirements of `MelodyStr::as_bytes`
/// - The returned `Buffer` must be freed with `free_buffer_with_len`
#[allow(clippy::missing_panics_doc, clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn encode_with_len(
    ptr: *mut libc::c_void,
    message: MelodyStr,
    options: &EncodeOptions,
) -> Buffer {
    let tokenizer = unsafe { tokenizer_ref(ptr) };
    let message = match unsafe { message.to_str_strict() } {
        None => "",
        Some(Ok(message)) => message,
        Some(Err(_)) => return Buffer::empty(),
    };
    let encoding = tokenizer
        .encode(message, options.add_special_tokens)
        .expect("failed to encode input");
    Buffer::new(&encoding, options)
}

/// Decodes token IDs back into a length-delimited string.
///
/// NUL bytes in the decoded text are preserved.
///
/// # Arguments
///
/// * `ptr` - Pointer to a `Tokenizer` instance
/// * `ids` - Array of token IDs to decode (may be null when `len` is 0)
/// * `len` - Number of token IDs in the array
/// * `skip_special_tokens` - Whether to omit special tokens from the output
///
/// # Returns
///
/// The decoded text. Must be freed with `melody_str_free`.
///
/// # Safety
///
/// - `ptr` must be a valid `Tokenizer` pointer
/// - `ids` must point to an array of at least `len` u32 values
/// - The returned string must be freed with `melody_str_free`
#[allow(clippy::missing_panics_doc, clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn decode_with_len(
    ptr: *mut libc::c_void,
    ids: *const u32,
    len: u32,
    skip_special_tokens: bool,
) -> MelodyStr {
    let tokenizer = unsafe { tokenizer_ref(ptr) };
    let ids_slice = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(ids, len as usize) }
    };
    let decoded = tokenizer
        .decode(ids_slice, skip_special_tokens)
        .expect("failed to decode input");
    MelodyStr::from_string(decoded)
}

/// Returns the vocabulary size of the tokenizer.
///
/// Gets the total number of tokens in the tokenizer's vocabulary,
/// including special tokens.
///
/// # Arguments
///
/// * `ptr` - Pointer to a `Tokenizer` instance
///
/// # Returns
///
/// The vocabulary size as a u32
///
/// # Safety
///
/// - `ptr` must be a valid `Tokenizer` pointer
#[allow(clippy::missing_panics_doc, clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vocab_size(ptr: *mut libc::c_void) -> u32 {
    let tokenizer: &Tokenizer;
    unsafe {
        tokenizer = ptr
            .cast::<Tokenizer>()
            .as_ref()
            .expect("failed to cast tokenizer");
    }
    u32::try_from(tokenizer.get_vocab_size(true)).unwrap()
}

/// Frees a tokenizer instance.
///
/// Deallocates memory for a tokenizer created by `from_bytes` or `from_file`.
///
/// # Arguments
///
/// * `ptr` - Pointer to a `Tokenizer` instance to free
///
/// # Safety
///
/// - `ptr` must be a valid pointer returned from `from_bytes` or `from_file`
/// - `ptr` must not be used after calling this function
/// - Calling with a null pointer is safe (no-op)
#[unsafe(no_mangle)]
pub extern "C" fn free_tokenizer(ptr: *mut ::libc::c_void) {
    if ptr.is_null() {
        return;
    }
    unsafe {
        drop(Box::from_raw(ptr.cast::<Tokenizer>()));
    }
}

/// Frees a buffer returned from `encode_with_len`.
///
/// Deallocates every token string, the token array and all other arrays.
///
/// # Arguments
///
/// * `buf` - The `Buffer` to free
///
/// # Safety
///
/// - `buf` must be a valid `Buffer` returned from `encode_with_len`
/// - `buf` must not be used after calling this function
/// - All pointers in the buffer must be valid or null
#[unsafe(no_mangle)]
pub extern "C" fn free_buffer_with_len(buf: Buffer) {
    unsafe {
        for token in free_raw_array(buf.tokens, buf.len) {
            token.free();
        }
        free_raw_array(buf.ids, buf.len);
        free_raw_array(buf.type_ids, buf.len);
        free_raw_array(buf.special_tokens_mask, buf.len);
        free_raw_array(buf.attention_mask, buf.len);
        free_raw_array(buf.offsets, buf.len * 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKENIZER_PATH: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tokenizers/data/multilingual+255k+bos+eos+sptok+fim+agents3.json"
    );

    const NUL_INPUTS: [&str; 6] = ["\0", "\0abc", "ab\0c", "abc\0", "\0\0", ""];

    fn load() -> Tokenizer {
        Tokenizer::from_file(TOKENIZER_PATH).unwrap()
    }

    fn into_ptr(tokenizer: Tokenizer) -> *mut libc::c_void {
        Box::into_raw(Box::new(tokenizer)).cast()
    }

    fn input(bytes: &[u8]) -> MelodyStr {
        MelodyStr {
            ptr: bytes.as_ptr(),
            len: bytes.len(),
        }
    }

    fn all_options(add_special_tokens: bool) -> EncodeOptions {
        EncodeOptions {
            add_special_tokens,
            return_type_ids: true,
            return_tokens: true,
            return_special_tokens_mask: true,
            return_attention_mask: true,
            return_offsets: true,
        }
    }

    unsafe fn slice<'a, T>(array: *const T, len: usize) -> &'a [T] {
        if array.is_null() {
            return &[];
        }
        unsafe { std::slice::from_raw_parts(array, len) }
    }

    fn assert_matches(buf: &Buffer, expected: &Encoding) {
        let len = buf.len;
        assert_eq!(len, expected.len());
        unsafe {
            assert_eq!(slice(buf.ids, len), expected.get_ids());
            assert_eq!(slice(buf.type_ids, len), expected.get_type_ids());
            assert_eq!(
                slice(buf.special_tokens_mask, len),
                expected.get_special_tokens_mask()
            );
            assert_eq!(
                slice(buf.attention_mask, len),
                expected.get_attention_mask()
            );
            let offsets: Vec<usize> = expected
                .get_offsets()
                .iter()
                .flat_map(|&(start, end)| [start, end])
                .collect();
            assert_eq!(slice(buf.offsets, len * 2), offsets);
            let tokens: Vec<&[u8]> = slice(buf.tokens, len)
                .iter()
                .map(|t| t.as_bytes().unwrap())
                .collect();
            let expected_tokens: Vec<&[u8]> =
                expected.get_tokens().iter().map(String::as_bytes).collect();
            assert_eq!(tokens, expected_tokens);
        }
    }

    #[test]
    fn test_encode_and_decode_with_len_preserve_nul() {
        let tokenizer = load();
        let ptr = into_ptr(load());
        for s in NUL_INPUTS {
            for add_special_tokens in [false, true] {
                let expected = tokenizer.encode(s, add_special_tokens).unwrap();
                if !s.is_empty() && !add_special_tokens {
                    assert!(!expected.is_empty(), "{s:?}");
                }
                let buf = unsafe {
                    encode_with_len(ptr, input(s.as_bytes()), &all_options(add_special_tokens))
                };
                assert_matches(&buf, &expected);

                for skip_special_tokens in [false, true] {
                    let decoded = unsafe {
                        decode_with_len(
                            ptr,
                            buf.ids,
                            u32::try_from(buf.len).unwrap(),
                            skip_special_tokens,
                        )
                    };
                    let expected_text = tokenizer
                        .decode(expected.get_ids(), skip_special_tokens)
                        .unwrap();
                    assert_eq!(
                        unsafe { decoded.as_bytes() },
                        Some(expected_text.as_bytes())
                    );
                    if skip_special_tokens {
                        assert_eq!(expected_text, s);
                    }
                    unsafe { decoded.free() };
                }
                free_buffer_with_len(buf);
            }
        }
        free_tokenizer(ptr);
    }

    #[test]
    fn test_encode_with_len_only_populates_requested_arrays() {
        let ptr = into_ptr(load());
        let options = EncodeOptions {
            add_special_tokens: false,
            return_type_ids: false,
            return_tokens: false,
            return_special_tokens_mask: false,
            return_attention_mask: false,
            return_offsets: false,
        };
        let buf = unsafe { encode_with_len(ptr, input(b"\0abc"), &options) };
        assert!(buf.len > 0);
        assert!(!buf.ids.is_null());
        assert!(buf.type_ids.is_null());
        assert!(buf.tokens.is_null());
        assert!(buf.special_tokens_mask.is_null());
        assert!(buf.attention_mask.is_null());
        assert!(buf.offsets.is_null());
        free_buffer_with_len(buf);
        free_tokenizer(ptr);
    }

    #[test]
    fn test_encode_with_len_absent_input_encodes_empty_string() {
        let tokenizer = load();
        let ptr = into_ptr(load());
        let expected = tokenizer.encode("", true).unwrap();
        let buf = unsafe { encode_with_len(ptr, MelodyStr::ABSENT, &all_options(true)) };
        assert_matches(&buf, &expected);
        free_buffer_with_len(buf);
        free_tokenizer(ptr);
    }

    #[test]
    fn test_empty_results_have_no_dangling_pointers() {
        let ptr = into_ptr(load());
        let buf = unsafe { encode_with_len(ptr, input(b""), &all_options(false)) };
        assert_eq!(buf.len, 0);
        assert!(buf.ids.is_null());
        assert!(buf.type_ids.is_null());
        assert!(buf.tokens.is_null());
        assert!(buf.special_tokens_mask.is_null());
        assert!(buf.attention_mask.is_null());
        assert!(buf.offsets.is_null());
        free_buffer_with_len(buf);

        let decoded = unsafe { decode_with_len(ptr, ptr::null(), 0, false) };
        assert_eq!(decoded.len, 0);
        assert!(decoded.ptr as usize >= 4096, "{:p}", decoded.ptr);
        unsafe { decoded.free() };
        free_tokenizer(ptr);
    }

    #[test]
    fn test_encode_with_len_invalid_utf8_returns_empty_buffer() {
        let ptr = into_ptr(load());
        let buf =
            unsafe { encode_with_len(ptr, input(&[b'a', 0xff, 0, b'b']), &all_options(true)) };
        assert_eq!(buf.len, 0);
        assert!(buf.ids.is_null());
        assert!(buf.type_ids.is_null());
        assert!(buf.tokens.is_null());
        assert!(buf.special_tokens_mask.is_null());
        assert!(buf.attention_mask.is_null());
        assert!(buf.offsets.is_null());
        free_buffer_with_len(buf);
        free_tokenizer(ptr);
    }
}
