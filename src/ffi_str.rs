//! Length-delimited strings for the C interfaces.
//!
//! A [`MelodyStr`] is a pointer plus a byte length, so it can carry NUL bytes,
//! unlike a NUL-terminated `char*`. The same type is used in both directions;
//! ownership depends on where it appears:
//!
//! - **Inputs** (function arguments and option structs) are owned by the
//!   caller. Melody only reads them during the call and never frees them.
//! - **Outputs** (return values and result structs) are owned by melody and
//!   are released only through the matching melody free function.
//!
//! A null `ptr` means "absent". A non-null `ptr` with `len == 0` means
//! "present and empty".

use std::borrow::Cow;
use std::ptr;
use std::str::Utf8Error;

/// What every empty output points at.
///
/// An empty `Box<[u8]>` has the dangling address 0x1. Go aborts with "invalid
/// pointer found on stack" when it copies a goroutine stack that holds a
/// pointer below 4096, so outputs must never carry one.
static EMPTY: u8 = 0;

/// Pointer plus byte length. May contain NUL; not NUL-terminated.
///
/// Mirrored by hand in `gobindings/melody.h` and
/// `gobindings/tokenizers/tokenizers.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MelodyStr {
    /// Start of the bytes, or null for "absent".
    pub ptr: *const u8,
    /// Number of bytes.
    pub len: usize,
}

impl MelodyStr {
    /// The "absent" value: a null pointer with length 0.
    pub const ABSENT: MelodyStr = MelodyStr {
        ptr: ptr::null(),
        len: 0,
    };

    /// Returns the bytes of an input, or `None` if it is absent.
    ///
    /// # Safety
    ///
    /// If `ptr` is non-null and `len > 0`, `ptr` must point to `len` readable
    /// bytes that stay valid and unmodified for `'a`.
    #[must_use]
    pub unsafe fn as_bytes<'a>(&self) -> Option<&'a [u8]> {
        if self.ptr.is_null() {
            return None;
        }
        if self.len == 0 {
            return Some(&[]);
        }
        Some(unsafe { std::slice::from_raw_parts(self.ptr, self.len) })
    }

    /// Returns an input as text, replacing invalid UTF-8 with U+FFFD.
    ///
    /// # Safety
    ///
    /// Same requirements as [`MelodyStr::as_bytes`].
    #[must_use]
    pub unsafe fn to_str_lossy<'a>(&self) -> Option<Cow<'a, str>> {
        unsafe { self.as_bytes() }.map(String::from_utf8_lossy)
    }

    /// Returns an input as text, or an error if it is not valid UTF-8.
    ///
    /// # Safety
    ///
    /// Same requirements as [`MelodyStr::as_bytes`].
    #[must_use]
    pub unsafe fn to_str_strict<'a>(&self) -> Option<Result<&'a str, Utf8Error>> {
        unsafe { self.as_bytes() }.map(std::str::from_utf8)
    }

    /// Creates an output that owns the bytes of `s`.
    ///
    /// An empty string points at a static byte, so it reads as "present and
    /// empty" rather than "absent". Release it with [`MelodyStr::free`].
    #[must_use]
    pub fn from_string(s: String) -> MelodyStr {
        if s.is_empty() {
            return MelodyStr {
                ptr: &raw const EMPTY,
                len: 0,
            };
        }
        let bytes: Box<[u8]> = s.into_bytes().into_boxed_slice();
        let len = bytes.len();
        MelodyStr {
            ptr: Box::into_raw(bytes).cast::<u8>().cast_const(),
            len,
        }
    }

    /// Creates an output from an optional string; `None` becomes absent.
    #[must_use]
    pub fn from_opt_string(s: Option<String>) -> MelodyStr {
        s.map_or(MelodyStr::ABSENT, MelodyStr::from_string)
    }

    /// Releases an output. Does nothing if it is absent or empty.
    ///
    /// # Safety
    ///
    /// `self` must have been created by [`MelodyStr::from_string`] (or be
    /// absent) and must not be used afterwards. Never call this on an input:
    /// inputs point at memory owned by the caller.
    pub unsafe fn free(self) {
        if self.ptr.is_null() || self.len == 0 {
            return;
        }
        let slice = ptr::slice_from_raw_parts_mut(self.ptr.cast_mut(), self.len);
        drop(unsafe { Box::from_raw(slice) });
    }
}

/// Releases a standalone string returned by melody, such as the result of
/// `decode_with_len`. Does nothing if the string is absent.
///
/// # Safety
///
/// Only call this on strings returned by melody, and only once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_str_free(s: MelodyStr) {
    unsafe { s.free() };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(bytes: &[u8]) -> MelodyStr {
        MelodyStr {
            ptr: bytes.as_ptr(),
            len: bytes.len(),
        }
    }

    #[test]
    fn test_round_trips_nul_and_empty() {
        for s in ["", "\0abc", "ab\0c", "abc\0", "\0", "\0\0"] {
            let out = MelodyStr::from_string(s.to_string());
            assert!(!out.ptr.is_null(), "{s:?} must be present");
            assert_eq!(unsafe { out.as_bytes() }, Some(s.as_bytes()));
            assert_eq!(unsafe { out.to_str_strict() }, Some(Ok(s)));
            unsafe { out.free() };
        }
    }

    #[test]
    fn test_empty_output_has_a_real_address() {
        let out = MelodyStr::from_string(String::new());
        assert!(
            out.ptr as usize >= 4096,
            "empty output points at {:p}; Go aborts on pointers below 4096",
            out.ptr
        );
        assert_eq!(out.len, 0);
        assert_eq!(unsafe { out.as_bytes() }, Some(&[][..]));
        unsafe { out.free() };
        unsafe { melody_str_free(MelodyStr::from_string(String::new())) };
    }

    #[test]
    fn test_absent_is_null_and_free_is_noop() {
        assert!(MelodyStr::from_opt_string(None).ptr.is_null());
        assert_eq!(unsafe { MelodyStr::ABSENT.as_bytes() }, None);
        let dangling = MelodyStr {
            ptr: ptr::NonNull::<u8>::dangling().as_ptr(),
            len: 0,
        };
        assert_eq!(unsafe { dangling.as_bytes() }, Some(&[][..]));
        unsafe { melody_str_free(MelodyStr::ABSENT) };
    }

    #[test]
    fn test_invalid_utf8_lossy_and_strict() {
        let bytes = [b'a', 0xff, b'\0', b'b'];
        let s = input(&bytes);
        assert_eq!(unsafe { s.to_str_lossy() }.as_deref(), Some("a\u{fffd}\0b"));
        assert!(matches!(unsafe { s.to_str_strict() }, Some(Err(_))));
    }
}
