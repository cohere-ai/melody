# Phase 1: Shared pointer-plus-length string type

Every later phase depends on this type and its helpers, so this phase lands first.

## C type (declared in both hand-written headers)

A single type, `MelodyStr`, is used in both directions (Q14). Ownership is set by **where** a `MelodyStr` appears, not by its type:

- **Inputs** (function arguments and option or input structs, from Go to Rust): owned by the caller. Melody only reads them during the call and never frees them.
- **Outputs** (return values and result structs, from Rust to Go): owned by melody. They are released only through the matching melody free function.

Declare the struct, with an identical definition, in both `gobindings/melody.h` and `gobindings/tokenizers/tokenizers.h`. The headers are compiled by separate Go packages (`gobindings` and `gobindings/tokenizers`), so they never appear in the same C translation unit and the duplicate definitions can't conflict. A shared header would need an extra include path in both cgo preambles for no benefit. Add a comment beside each copy pointing at the other, so they are changed together.

```c
/* Pointer + byte length. May contain NUL; not NUL-terminated.
 * ptr == NULL means "absent"; non-NULL ptr with len == 0 means "empty".
 * Inputs (arguments, option structs): owned by the caller, only read by melody.
 * Outputs (result structs, return values): owned by melody, released via the
 * matching melody free function. */
struct MelodyStr {
  const uint8_t *ptr;
  size_t len;
};
```

It is passed by value, which is two machine words.

## Rust (`src/ffi_str.rs`, new module, compiled when either `ffi` or `tkzrs` is enabled)

- `#[repr(C)] pub struct MelodyStr { ptr: *const u8, len: usize }`, with the helpers below as methods.
- `unsafe fn as_bytes<'a>(&self) -> Option<&'a [u8]>` (reads an input):
  - returns `None` when `ptr` is null;
  - returns `Some(&[])` when `len == 0`, without calling `slice::from_raw_parts` on a dangling or null pointer;
  - otherwise returns `Some(slice::from_raw_parts(ptr, len))`.
- `unsafe fn to_str_lossy(&self) -> Option<Cow<str>>` and `unsafe fn to_str_strict(&self) -> Option<Result<&str, Utf8Error>>`. Each call site keeps the UTF-8 behaviour it has today: `to_string_lossy` sites stay lossy, and `to_str` sites stay strict.
- `fn from_string(s: String) -> MelodyStr` (creates an output): `into_bytes().into_boxed_slice()`, then `Box::into_raw`, recording `len`. An empty string naturally gets Rust's non-null dangling pointer with `len` 0. That is "present and empty", and freeing it is valid.
- `fn from_opt_string(s: Option<String>) -> MelodyStr`: `None` becomes `{ ptr: NULL, len: 0 }` ("absent"), and `Some(s)` becomes `from_string(s)`. Use it for every output field that is optional today (where the current code emits a NULL `char*`). NULL is reserved for "absent" and is never used for an empty string, so Go can keep telling the two apart.
- `unsafe fn free(self)` (releases an output): no-op when `ptr` is NULL; otherwise casts `ptr` to `*mut u8` and rebuilds the `Box<[u8]>` from `slice_from_raw_parts_mut(ptr, len)`. The cast is sound because outputs are always allocated by `from_string`. **It must only be called on outputs**: inputs point at Go memory. **It must never use `CString::from_raw`**, because that frees with a `strlen`-derived size, which is undefined behaviour once the data contains NULs.
- `#[unsafe(no_mangle)] extern "C" fn melody_str_free(s: MelodyStr)` for standalone outputs such as the tokenizer's decode result. Its doc comment and header comment say "only for strings returned by melody".
- Unit tests:
  - a round trip of a string containing NULs at the start, middle and end;
  - the empty string: `from_string("")` has a non-null `ptr` and `len` 0, and frees cleanly;
  - an absent string: `from_opt_string(None)` has a NULL `ptr`, and `free` on it is a no-op;
  - an invalid UTF-8 input on both the lossy and the strict path.

## Go (`gobindings/internal/cstr` or unexported helpers per package)

There is one C type, `C.struct_MelodyStr`, with two helpers:

- `toMelodyStr(s string) C.struct_MelodyStr` for Go-to-Rust (plus a C-memory-copy variant for struct fields, see below);
- `fromMelodyStr(s C.struct_MelodyStr) string` for Rust-to-Go.

The cgo pointer-passing rules decide which strategy each call site uses:

| Situation | Strategy |
|---|---|
| A string passed **directly as a function argument** (e.g. `encode`, `write_decoded`, the vision `text`) | Pass the Go memory directly: `C.struct_MelodyStr{ptr: (*C.uint8_t)(unsafe.Pointer(unsafe.StringData(s))), len: C.size_t(len(s))}`. This is allowed because string bytes contain no Go pointers and Rust doesn't keep the pointer after the call. It also removes today's `C.CString` malloc and copy. |
| A string stored **inside C-allocated structs or arrays** (templating messages, tools, stop lists) | Copy into C memory with `C.CBytes([]byte(s))` (or `C.malloc` plus `copy`), keep the explicit length, and free it the way the existing code frees its `C.CString`s. Go must not store Go pointers in C memory. |
| Absent vs empty | Keep today's convention: for `Content.Text`, `Content.Thinking` and `ToolCallID`, `""` means absent and is sent as `ptr = NULL`. Elsewhere, an empty string is sent as a non-null pointer with `len` 0. With the direct-argument strategy, `unsafe.StringData("")` may return nil, so for non-optional arguments Rust has to treat `len == 0` as empty whatever the pointer is. |
| Reading output | `C.GoStringN((*C.char)(unsafe.Pointer(s.ptr)), C.int(s.len))`, then free through the owning `*_free` function. Guard against `len > math.MaxInt32` (`C.GoStringN` takes a C int), or use `unsafe.String` plus a copy instead. |

Add a Go test that runs a NUL-containing string through each helper under `GOEXPERIMENT=cgocheck2` (or `GODEBUG=cgocheck=1`, the default) so pointer-rule violations are caught.

## Done when

- The new type exists in Rust, both headers and Go, with matching layout. Following Q8, layout is checked by review only, with no layout tests.
- The helper unit tests pass, and `cargo clippy --all-features -- -Dwarnings` is clean.
