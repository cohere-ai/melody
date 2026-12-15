use crate::ffi_str::MelodyStr;
use std::ffi::CStr;
use std::panic::{AssertUnwindSafe, catch_unwind};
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

/// C-compatible buffer containing tokenization results.
///
/// This structure holds the output from tokenization operations, including
/// token IDs and various metadata. All pointer fields must be freed with
/// `free_buffer` to avoid memory leaks.
///
/// Deprecated: use `BufferWithLen` (returned by `encode_with_len`).
#[repr(C)]
pub struct Buffer {
    ids: *mut u32,
    type_ids: *mut u32,
    special_tokens_mask: *mut u32,
    attention_mask: *mut u32,
    tokens: *mut *mut libc::c_char,
    offsets: *mut usize,
    len: usize,
}

/// C-compatible buffer containing tokenization results, returned by
/// `encode_with_len`.
///
/// Same layout as `Buffer`, except that token strings are length-delimited
/// `MelodyStr`s (so they may contain NUL). Every array holds `len` entries,
/// except `offsets`, which holds `2 * len` (start, end) pairs. Free it with
/// `free_buffer_with_len`.
#[repr(C)]
pub struct BufferWithLen {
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
/// Pointer to the created `Tokenizer` instance, or null if the bytes don't
/// contain a valid tokenizer configuration. Must be freed with `free_tokenizer`.
///
/// # Safety
///
/// - `bytes` must point to valid memory of at least `len` bytes
/// - The returned pointer must be freed with `free_tokenizer`
#[allow(clippy::missing_panics_doc, clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn from_bytes(
    bytes: *const u8,
    len: u32,
    opts: &TokenizerOptions,
) -> *mut Tokenizer {
    catch_unwind(AssertUnwindSafe(|| {
        let bytes_slice = unsafe { std::slice::from_raw_parts(bytes, len as usize) };
        let mut tokenizer = Tokenizer::from_bytes(bytes_slice).expect("failed to create tokenizer");
        tokenizer.set_encode_special_tokens(opts.encode_special_tokens);
        Box::into_raw(Box::new(tokenizer))
    }))
    .unwrap_or(ptr::null_mut())
}

/// Returns null if the configuration is invalid or `dir` is not 0 (left) or
/// 1 (right).
///
/// TODO merge with `from_bytes` and pass truncation params as an argument to `TokenizerOptions`
#[allow(clippy::missing_panics_doc, clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn from_bytes_with_truncation(
    bytes: *const u8,
    len: u32,
    max_len: usize,
    dir: u8,
) -> *mut Tokenizer {
    catch_unwind(AssertUnwindSafe(|| {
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
    }))
    .unwrap_or(ptr::null_mut())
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
    catch_unwind(AssertUnwindSafe(|| {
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
    }))
    .unwrap_or(ptr::null_mut())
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

fn encode_impl(tokenizer: &Tokenizer, message: &str, options: &EncodeOptions) -> Encoding {
    tokenizer
        .encode(message, options.add_special_tokens)
        .expect("failed to encode input")
}

fn decode_impl(tokenizer: &Tokenizer, ids: &[u32], skip_special_tokens: bool) -> String {
    tokenizer
        .decode(ids, skip_special_tokens)
        .expect("failed to decode input")
}

fn into_raw_array<T>(values: Vec<T>) -> *mut T {
    Box::into_raw(values.into_boxed_slice()).cast::<T>()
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

/// The arrays shared by `Buffer` and `BufferWithLen`.
struct NumericArrays {
    ids: *mut u32,
    type_ids: *mut u32,
    special_tokens_mask: *mut u32,
    attention_mask: *mut u32,
    offsets: *mut usize,
    len: usize,
}

impl NumericArrays {
    fn new(encoding: &Encoding, options: &EncodeOptions) -> Self {
        let optional = |enabled: bool, values: &[u32]| {
            if enabled {
                into_raw_array(values.to_vec())
            } else {
                ptr::null_mut()
            }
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
        NumericArrays {
            ids: into_raw_array(encoding.get_ids().to_vec()),
            type_ids: optional(options.return_type_ids, encoding.get_type_ids()),
            special_tokens_mask: optional(
                options.return_special_tokens_mask,
                encoding.get_special_tokens_mask(),
            ),
            attention_mask: optional(options.return_attention_mask, encoding.get_attention_mask()),
            offsets,
            len: encoding.len(),
        }
    }

    /// # Safety
    ///
    /// Every pointer must be null or come from `NumericArrays::new` with the
    /// same `len`.
    unsafe fn free(self) {
        unsafe {
            free_raw_array(self.ids, self.len);
            free_raw_array(self.type_ids, self.len);
            free_raw_array(self.special_tokens_mask, self.len);
            free_raw_array(self.attention_mask, self.len);
            free_raw_array(self.offsets, self.len * 2);
        }
    }
}

fn tokens_array<T>(
    encoding: &Encoding,
    options: &EncodeOptions,
    to_raw: impl Fn(String) -> T,
) -> *mut T {
    if !options.return_tokens {
        return ptr::null_mut();
    }
    into_raw_array(encoding.get_tokens().iter().cloned().map(to_raw).collect())
}

/// Encodes a text string into token IDs.
///
/// Tokenizes the input text and returns a `Buffer` containing the results.
/// The buffer contents depend on the `EncodeOptions` configuration.
///
/// Deprecated: use `encode_with_len`. This function stops reading `message`
/// at the first NUL byte.
///
/// # Arguments
///
/// * `ptr` - Pointer to a `Tokenizer` instance
/// * `message` - Null-terminated C string to encode
/// * `options` - Options controlling what information to return
///
/// # Returns
///
/// A `Buffer` containing the encoding results. Must be freed with `free_buffer`.
///
/// # Safety
///
/// - `ptr` must be a valid `Tokenizer` pointer
/// - `message` must be a valid null-terminated C string
/// - The returned `Buffer` must be freed with `free_buffer`
#[allow(clippy::missing_panics_doc, clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn encode(
    ptr: *mut libc::c_void,
    message: *const libc::c_char,
    options: &EncodeOptions,
) -> Buffer {
    let tokenizer = unsafe { tokenizer_ref(ptr) };
    let message_cstr = unsafe { CStr::from_ptr(message) };
    let Ok(message) = message_cstr.to_str() else {
        return Buffer {
            ids: ptr::null_mut(),
            tokens: ptr::null_mut(),
            len: 0,
            type_ids: ptr::null_mut(),
            special_tokens_mask: ptr::null_mut(),
            attention_mask: ptr::null_mut(),
            offsets: ptr::null_mut(),
        };
    };

    let encoding = encode_impl(tokenizer, message, options);
    let arrays = NumericArrays::new(&encoding, options);
    Buffer {
        ids: arrays.ids,
        type_ids: arrays.type_ids,
        special_tokens_mask: arrays.special_tokens_mask,
        attention_mask: arrays.attention_mask,
        tokens: tokens_array(&encoding, options, |s| {
            std::ffi::CString::new(s).unwrap().into_raw()
        }),
        offsets: arrays.offsets,
        len: arrays.len,
    }
}

/// Encodes a length-delimited string into token IDs.
///
/// Unlike `encode`, the whole of `message` is encoded, including NUL bytes.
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
/// A `BufferWithLen` containing the encoding results. Must be freed with
/// `free_buffer_with_len`.
///
/// # Safety
///
/// - `ptr` must be a valid `Tokenizer` pointer
/// - `message` must satisfy the requirements of `MelodyStr::as_bytes`
/// - The returned `BufferWithLen` must be freed with `free_buffer_with_len`
#[allow(clippy::missing_panics_doc, clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn encode_with_len(
    ptr: *mut libc::c_void,
    message: MelodyStr,
    options: &EncodeOptions,
) -> BufferWithLen {
    let tokenizer = unsafe { tokenizer_ref(ptr) };
    let message = match unsafe { message.to_str_strict() } {
        None => "",
        Some(Ok(message)) => message,
        Some(Err(_)) => {
            return BufferWithLen {
                ids: ptr::null_mut(),
                type_ids: ptr::null_mut(),
                special_tokens_mask: ptr::null_mut(),
                attention_mask: ptr::null_mut(),
                tokens: ptr::null_mut(),
                offsets: ptr::null_mut(),
                len: 0,
            };
        }
    };

    let encoding = encode_impl(tokenizer, message, options);
    let arrays = NumericArrays::new(&encoding, options);
    BufferWithLen {
        ids: arrays.ids,
        type_ids: arrays.type_ids,
        special_tokens_mask: arrays.special_tokens_mask,
        attention_mask: arrays.attention_mask,
        tokens: tokens_array(&encoding, options, MelodyStr::from_string),
        offsets: arrays.offsets,
        len: arrays.len,
    }
}

/// Decodes token IDs back into text.
///
/// Converts an array of token IDs back into a human-readable string.
///
/// Deprecated: use `decode_with_len`. This function returns null when the
/// decoded text contains a NUL byte.
///
/// # Arguments
///
/// * `ptr` - Pointer to a `Tokenizer` instance
/// * `ids` - Array of token IDs to decode
/// * `len` - Number of token IDs in the array
/// * `skip_special_tokens` - Whether to omit special tokens from the output
///
/// # Returns
///
/// Null-terminated C string containing the decoded text, or null if decoding fails.
/// Must be freed with `free_string`.
///
/// # Safety
///
/// - `ptr` must be a valid `Tokenizer` pointer
/// - `ids` must point to an array of at least `len` u32 values
/// - The returned string must be freed with `free_string`
#[allow(clippy::missing_panics_doc, clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn decode(
    ptr: *mut libc::c_void,
    ids: *const u32,
    len: u32,
    skip_special_tokens: bool,
) -> *mut libc::c_char {
    let tokenizer = unsafe { tokenizer_ref(ptr) };
    let ids_slice = unsafe { std::slice::from_raw_parts(ids, len as usize) };

    let string = decode_impl(tokenizer, ids_slice, skip_special_tokens);
    match std::ffi::CString::new(string) {
        Ok(c_string) => c_string.into_raw(),
        Err(_) => ptr::null_mut(),
    }
}

/// Decodes token IDs back into a length-delimited string.
///
/// Unlike `decode`, NUL bytes in the decoded text are preserved.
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
    MelodyStr::from_string(decode_impl(tokenizer, ids_slice, skip_special_tokens))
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
/// The vocabulary size as a u32, or 0 if it cannot be determined
///
/// # Safety
///
/// - `ptr` must be a valid `Tokenizer` pointer
#[allow(clippy::missing_panics_doc, clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vocab_size(ptr: *mut libc::c_void) -> u32 {
    catch_unwind(AssertUnwindSafe(|| {
        let tokenizer = unsafe { tokenizer_ref(ptr) };
        u32::try_from(tokenizer.get_vocab_size(true)).unwrap()
    }))
    .unwrap_or(0)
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

/// Frees a buffer returned from encoding.
///
/// Deallocates all memory associated with a `Buffer` structure,
/// including all internal arrays.
///
/// Deprecated: use `encode_with_len` and `free_buffer_with_len`.
///
/// # Arguments
///
/// * `buf` - The `Buffer` to free
///
/// # Safety
///
/// - `buf` must be a valid `Buffer` returned from `encode`
/// - `buf` must not be used after calling this function
/// - All pointers in the buffer must be valid or null
#[unsafe(no_mangle)]
pub extern "C" fn free_buffer(buf: Buffer) {
    unsafe {
        for s in free_raw_array(buf.tokens, buf.len) {
            drop(std::ffi::CString::from_raw(s));
        }
        NumericArrays {
            ids: buf.ids,
            type_ids: buf.type_ids,
            special_tokens_mask: buf.special_tokens_mask,
            attention_mask: buf.attention_mask,
            offsets: buf.offsets,
            len: buf.len,
        }
        .free();
    }
}

/// Frees a buffer returned from `encode_with_len`.
///
/// Deallocates every token string, the token array and all other arrays.
///
/// # Arguments
///
/// * `buf` - The `BufferWithLen` to free
///
/// # Safety
///
/// - `buf` must be a valid `BufferWithLen` returned from `encode_with_len`
/// - `buf` must not be used after calling this function
/// - All pointers in the buffer must be valid or null
#[unsafe(no_mangle)]
pub extern "C" fn free_buffer_with_len(buf: BufferWithLen) {
    unsafe {
        for token in free_raw_array(buf.tokens, buf.len) {
            token.free();
        }
        NumericArrays {
            ids: buf.ids,
            type_ids: buf.type_ids,
            special_tokens_mask: buf.special_tokens_mask,
            attention_mask: buf.attention_mask,
            offsets: buf.offsets,
            len: buf.len,
        }
        .free();
    }
}

/// Frees a C string returned from decode.
///
/// Deallocates memory for a string returned by `decode`.
///
/// Deprecated: use `decode_with_len` and `melody_str_free`.
///
/// # Arguments
///
/// * `ptr` - Pointer to a C string to free
///
/// # Safety
///
/// - `ptr` must be a valid pointer returned from `decode`
/// - `ptr` must not be used after calling this function
/// - Calling with a null pointer is safe (no-op)
#[allow(clippy::missing_safety_doc)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn free_string(ptr: *mut libc::c_char) {
    if ptr.is_null() {
        return;
    }
    unsafe {
        drop(std::ffi::CString::from_raw(ptr));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokenizers::tokenizer::{TruncationDirection, TruncationParams};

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

    fn assert_matches(buf: &BufferWithLen, expected: &Encoding) {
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
    fn encode_and_decode_with_len_preserve_nul() {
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
    fn encode_with_len_only_populates_requested_arrays() {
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
    fn encode_with_len_absent_input_encodes_empty_string() {
        let tokenizer = load();
        let ptr = into_ptr(load());
        let expected = tokenizer.encode("", true).unwrap();
        let buf = unsafe { encode_with_len(ptr, MelodyStr::ABSENT, &all_options(true)) };
        assert_matches(&buf, &expected);
        free_buffer_with_len(buf);
        free_tokenizer(ptr);
    }

    #[test]
    fn encode_with_len_invalid_utf8_returns_empty_buffer() {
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

    #[test]
    fn encode_with_len_truncates_like_rust_with_nul_past_max_len() {
        const MAX_LEN: usize = 16;
        let config = std::fs::read(TOKENIZER_PATH).unwrap();
        let text = format!("{}\0tail", "hello world ".repeat(200));
        for (dir, direction) in [
            (0, TruncationDirection::Left),
            (1, TruncationDirection::Right),
        ] {
            let mut tokenizer = load();
            tokenizer
                .with_truncation(Some(TruncationParams {
                    max_length: MAX_LEN,
                    direction,
                    ..Default::default()
                }))
                .unwrap();
            let expected = tokenizer.encode(text.as_str(), true).unwrap();
            assert_eq!(expected.len(), MAX_LEN);

            let ptr = unsafe {
                from_bytes_with_truncation(
                    config.as_ptr(),
                    u32::try_from(config.len()).unwrap(),
                    MAX_LEN,
                    dir,
                )
            };
            assert!(!ptr.is_null());
            let buf =
                unsafe { encode_with_len(ptr.cast(), input(text.as_bytes()), &all_options(true)) };
            assert_matches(&buf, &expected);
            free_buffer_with_len(buf);
            free_tokenizer(ptr.cast());
        }
    }

    #[test]
    fn construction_failures_return_null() {
        let config = std::fs::read(TOKENIZER_PATH).unwrap();
        let config_len = u32::try_from(config.len()).unwrap();
        let invalid = b"not a tokenizer";
        let opts = TokenizerOptions {
            encode_special_tokens: false,
        };
        unsafe {
            assert!(from_bytes(invalid.as_ptr(), 15, &opts).is_null());
            assert!(from_bytes_with_truncation(invalid.as_ptr(), 15, 16, 1).is_null());
            assert!(from_bytes_with_truncation(config.as_ptr(), config_len, 16, 7).is_null());
            assert!(from_file(c"/nonexistent/tokenizer.json".as_ptr()).is_null());
            assert_eq!(vocab_size(ptr::null_mut()), 0);
        }
    }
}
