# Phase 1: Shared pointer-plus-length string types

Every later phase depends on these types and helpers, so this phase lands first.

## C types (declared in both hand-written headers)

Declare the two structs, with identical definitions, in both `gobindings/melody.h` and `gobindings/tokenizers/tokenizers.h`. The headers are compiled by separate Go packages (`gobindings` and `gobindings/tokenizers`), so they never appear in the same C translation unit and the duplicate definitions can't conflict. A shared header would need an extra include path in both cgo preambles for no benefit. Add a comment beside each copy pointing at the other, so they are changed together.

```c
/* Borrowed, read-only bytes. ptr == NULL means "absent"; len == 0 with
 * non-NULL ptr means "present and empty". Not NUL-terminated. */
struct MelodyStr {
  const uint8_t *ptr;
  size_t len;
};

/* Rust-allocated bytes. Must be freed by Rust using len (never strlen).
 * ptr == NULL means "absent"; an empty-but-present string has a non-NULL
 * ptr and len == 0. */
struct MelodyOwnedStr {
  uint8_t *ptr;
  size_t len;
};
```

Both are passed by value, which is two machine words.

## Rust (`src/ffi_str.rs`, new module, compiled when either `ffi` or `tkzrs` is enabled)

- `#[repr(C)] pub struct MelodyStr { ptr: *const u8, len: usize }` and `#[repr(C)] pub struct MelodyOwnedStr { ptr: *mut u8, len: usize }`.
- `unsafe fn as_bytes<'a>(s: MelodyStr) -> Option<&'a [u8]>`:
  - returns `None` when `ptr` is null;
  - returns `Some(&[])` when `len == 0`, without calling `slice::from_raw_parts` on a dangling or null pointer;
  - otherwise returns `Some(slice::from_raw_parts(ptr, len))`.
- `unsafe fn to_str_lossy(s) -> Option<Cow<str>>` and `unsafe fn to_str_strict(s) -> Option<Result<&str, Utf8Error>>`. Each call site keeps the UTF-8 behaviour it has today: `to_string_lossy` sites stay lossy, and `to_str` sites stay strict.
- `fn owned(s: String) -> MelodyOwnedStr`: `into_bytes().into_boxed_slice()`, then `Box::into_raw`, recording `len`. An empty string naturally gets Rust's non-null dangling pointer with `len` 0. That is "present and empty", and freeing it with `free_owned` is valid.
- `fn owned_opt(s: Option<String>) -> MelodyOwnedStr`: `None` becomes `{ ptr: NULL, len: 0 }` ("absent"), and `Some(s)` becomes `owned(s)`. Use it for every output field that is optional today (where the current code emits a NULL `char*`). NULL is reserved for "absent" and is never used for an empty string, so Go can keep telling the two apart.
- `unsafe fn free_owned(s: MelodyOwnedStr)`: no-op when `ptr` is NULL; otherwise rebuilds the `Box<[u8]>` from `slice_from_raw_parts_mut(ptr, len)`. **It must never use `CString::from_raw`**, because that frees with a `strlen`-derived size, which is undefined behaviour once the data contains NULs.
- `#[unsafe(no_mangle)] extern "C" fn melody_owned_str_free(s: MelodyOwnedStr)` for standalone outputs such as the tokenizer's decode result.
- Unit tests:
  - a round trip of a string containing NULs at the start, middle and end;
  - the empty string: `owned("")` has a non-null `ptr` and `len` 0, and frees cleanly;
  - an absent string: `owned_opt(None)` has a NULL `ptr`, and `free_owned` on it is a no-op;
  - an invalid UTF-8 input on both the lossy and the strict path.

## Go (`gobindings/internal/cstr` or unexported helpers per package)

The cgo pointer-passing rules decide which strategy each call site uses:

| Situation | Strategy |
|---|---|
| A string passed **directly as a function argument** (e.g. `encode`, `write_decoded`, the vision `text`) | Pass the Go memory directly: `C.struct_MelodyStr{ptr: (*C.uint8_t)(unsafe.Pointer(unsafe.StringData(s))), len: C.size_t(len(s))}`. This is allowed because string bytes contain no Go pointers and Rust doesn't keep the pointer after the call. It also removes today's `C.CString` malloc and copy. |
| A string stored **inside C-allocated structs or arrays** (templating messages, tools, stop lists) | Copy into C memory with `C.CBytes([]byte(s))` (or `C.malloc` plus `copy`), keep the explicit length, and free it the way the existing code frees its `C.CString`s. Go must not store Go pointers in C memory. |
| Absent vs empty | Keep today's convention: for `Content.Text`, `Content.Thinking` and `ToolCallID`, `""` means absent and is sent as `ptr = NULL`. Elsewhere, an empty string is sent as a non-null pointer with `len` 0. With the direct-argument strategy, `unsafe.StringData("")` may return nil, so for non-optional arguments Rust has to treat `len == 0` as empty whatever the pointer is. |
| Reading output | `C.GoStringN((*C.char)(unsafe.Pointer(s.ptr)), C.int(s.len))`, then free through the owning `*_free` function. Guard against `len > math.MaxInt32` (`C.GoStringN` takes a C int), or use `unsafe.String` plus a copy instead. |

Add a Go test that runs a NUL-containing string through each helper under `GOEXPERIMENT=cgocheck2` (or `GODEBUG=cgocheck=1`, the default) so pointer-rule violations are caught.

## Done when

- The new types exist in Rust, the header(s) and Go, with matching layout. Following Q8, layout is checked by review only, with no layout tests.
- The helper unit tests pass, and `cargo clippy --all-features -- -Dwarnings` is clean.
