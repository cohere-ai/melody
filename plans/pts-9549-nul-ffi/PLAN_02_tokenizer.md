# Phase 2: Tokenizer C interface (the Embed v4 fix)

Files: `src/tokenizers.rs`, `gobindings/tokenizers/tokenizers.h`, `gobindings/tokenizers/tokenizer.go`, `release/main.go`.

## Rust: new symbols

The old symbols stay as deprecated wrappers (Q1).

1. **`encode_with_len(ptr, message: MelodyStr, options: &EncodeOptions) -> BufferWithLen`**
   - Reads the input with `ffi_str::as_bytes`. A null or empty input is encoded as `""`.
   - Invalid UTF-8 keeps today's behaviour and returns an empty encoding (Q5), via `str::from_utf8` on the full slice. Document it in the doc comment.
   - Wrap the body in `catch_unwind`. On panic, return an empty `BufferWithLen` (all pointers NULL, `len` 0), the same as an empty encoding. There is no error field (Q15): Go's `Encode` has no error return to pass it to. A non-empty input that comes back with no tokens is detected in blobheart instead (see Phase 5).
2. **`decode_with_len(ptr, ids, len, skip_special_tokens) -> MelodyStr`**. Interior NULs are preserved. Free it with `melody_str_free`. Wrap it in `catch_unwind`; on panic or decode failure, return an absent string (`ptr` NULL), which Go turns into `""` as today.
3. **Token strings in `Buffer.tokens`.** Today these are built with `CString::new(s).unwrap()`, which aborts the process if a token contains a NUL. Byte-level BPE (the Embed v4 tokenizer) maps NUL to a printable character, but WordPiece-style or character tokenizers can produce a raw `"\0"` token. Fix: `encode_with_len` returns tokens as an array of `MelodyStr` in `BufferWithLen.tokens` (see Buffer changes).
4. **The old `encode` / `decode`** become thin wrappers over a shared internal `fn encode_impl(&Tokenizer, &str, &EncodeOptions) -> Encoding` / `fn decode_impl(...) -> String`. They are not wrappers over the new C functions, because the output struct types differ. The old `encode` keeps reading its input with `CStr::from_ptr` (legacy truncation preserved), builds the old `Buffer` exactly as today, and keeps its `CString::new(...).unwrap()` token path. The old `decode` keeps returning NULL when the output contains a NUL. Their behaviour is unchanged. Mark both `#[deprecated]` in the doc comments and the header. Keep their exact signatures.
5. **Panic safety for all tokenizer C functions.** `from_bytes`, `from_bytes_with_truncation` (which calls `panic!` on an invalid direction), `from_file` and `vocab_size` currently abort the process on panic. Wrap them in `catch_unwind` and return null or 0 on failure. Go's `FromBytes`, `FromBytesWithTruncation` and `FromFile` return a non-nil `error` when Rust returns NULL (Q11). Their signatures already include `error`.

## Buffer changes

The current `Buffer` can't carry token strings that contain NUL, and its `len` type doesn't match Rust. The new struct is used only by the new symbols. It differs from `Buffer` in exactly those two places:

```c
struct BufferWithLen {
  uint32_t *ids;
  uint32_t *type_ids;
  uint32_t *special_tokens_mask;
  uint32_t *attention_mask;
  struct MelodyStr *tokens;  /* len entries */
  size_t *offsets;           /* 2 * len entries */
  size_t len;
};
void free_buffer_with_len(struct BufferWithLen buf);
```

`free_buffer_with_len` frees each token with `MelodyStr::free`, then the token array, then the numeric arrays as `free_buffer` does today.

## Header drift to fix in `tokenizers.h`

These are existing mismatches between the header and Rust:

| Item | Header | Rust | Fix |
|---|---|---|---|
| `Buffer.tokens` | `char *` | `*mut *mut c_char` | `char **` |
| `Buffer.len` | `uint32_t` | `usize` | `size_t`. It works today only because the machine is little-endian and padding makes the sizes match. |
| `from_bytes_with_truncation` `max_len` | `uint32_t` | `usize` | `size_t`. Go passes a 32-bit value into a 64-bit argument, so the upper register bits aren't guaranteed to be zero. |
| `EncodeOptions.add_special_token` | singular | `add_special_tokens` | Cosmetic, but rename for clarity. Field order and layout already match. |

The Go code changes too: `uintVecToSlice` / `offsetVecToSlice` keep working, and `res.len` becomes `C.size_t`.

## Go wrapper (`tokenizer.go`)

- `Encode` and `EncodeWithOptions` call `C.encode_with_len` with the direct-argument `MelodyStr` (no `C.CString`) and read `BufferWithLen`. Tokens come from `C.GoStringN`.
- `Decode` calls `C.decode_with_len` and uses `C.GoStringN` plus `melody_str_free`.
- **Public Go signatures stay the same**, so blobheart and Dory only need a version bump. Encode failures (invalid UTF-8 or a caught panic) come back as an empty result, exactly as today, except that a panic no longer aborts the process.
- Keep the existing `len == 0 → nil` / `Encoding{}` behaviour for a truly empty encoding. After this fix, a NUL-only input is encoded as real tokens instead of being treated as empty.
- `FromBytesWithTruncation`: pass `C.size_t(maxLen)`.

## Done when

- Go tests in a new `gobindings/tokenizers/tokenizer_test.go` (see Phase 5) show that `"\x00abc"`, `"ab\x00c"`, `"abc\x00"` and `"\x00"` encode to the same IDs as a pure-Rust `Tokenizer::encode` on the same input, and that `Decode(Encode(s))` round-trips NULs on a tokenizer that preserves them.
- `release/main.go` still builds and runs.
