# Phase 2: Tokenizer C interface (the Embed v4 fix)

Files: `src/tokenizers.rs`, `gobindings/tokenizers/tokenizers.h`, `gobindings/tokenizers/tokenizer.go`, `release/main.go`.

## Rust: new symbols

The old symbols stay as deprecated wrappers (Q1).

1. **`encode_with_len(ptr, message: MelodyStr, options: &EncodeOptions) -> BufferWithLen`**
   - Reads the input with `ffi_str::as_bytes`. A null or empty input is encoded as `""`.
   - Invalid UTF-8 keeps today's behaviour and returns an empty encoding (Q5), via `str::from_utf8` on the full slice. Document it in the doc comment.
   - No `catch_unwind` (Q16). A tokenizer encode error keeps today's behaviour: `.expect` panics and the process aborts. There is no error field either (Q15).
2. **`decode_with_len(ptr, ids, len, skip_special_tokens) -> MelodyStr`**. Interior NULs are preserved. Free it with `melody_str_free`. No `catch_unwind` (Q16): a tokenizer decode error keeps today's abort behaviour.
3. **Token strings in `Buffer.tokens`.** Today these are built with `CString::new(s).unwrap()`, which aborts the process if a token contains a NUL. Byte-level BPE (the Embed v4 tokenizer) maps NUL to a printable character, but WordPiece-style or character tokenizers can produce a raw `"\0"` token. Fix: `encode_with_len` returns tokens as an array of `MelodyStr` in `BufferWithLen.tokens` (see Buffer changes).
4. **The old `encode` / `decode`** become thin wrappers over a shared internal `fn encode_impl(&Tokenizer, &str, &EncodeOptions) -> Encoding` / `fn decode_impl(...) -> String`. They are not wrappers over the new C functions, because the output struct types differ. The old `encode` keeps reading its input with `CStr::from_ptr` (legacy truncation preserved), builds the old `Buffer` exactly as today, and keeps its `CString::new(...).unwrap()` token path. The old `decode` keeps returning NULL when the output contains a NUL. Their behaviour is unchanged. Mark both `#[deprecated]` in the doc comments and the header. Keep their exact signatures.
5. **Panic safety for the tokenizer construction functions only** (encode and decode keep aborting, Q16). `from_bytes`, `from_bytes_with_truncation` (which calls `panic!` on an invalid direction), `from_file` and `vocab_size` currently abort the process on panic. Wrap them in `catch_unwind` and return null or 0 on failure. Go's `FromBytes`, `FromBytesWithTruncation` and `FromFile` return a non-nil `error` when Rust returns NULL (Q11). Their signatures already include `error`.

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

## Existing `tokenizers.h` mismatches

Only one existing mismatch is fixed (Q17): `from_bytes_with_truncation`'s `max_len` is `uint32_t` in the header but `usize` in Rust. Change the header to `size_t`. Go passes a 32-bit value into a 64-bit argument, and the calling conventions don't guarantee the upper bits are zero. It has worked in practice, but this function stays in use (blobheart's Embed truncation path) and the fix is one line.

These mismatches are left alone on purpose. They're harmless at runtime, and they sit on the old `Buffer`, which Go stops using:

- `Buffer.tokens`: declared `char *`, really `char **`. Go casts the pointer itself.
- `Buffer.len`: declared `uint32_t`, really `usize`. Same size thanks to padding, and correct on little-endian targets.
- `EncodeOptions.add_special_token`: the name differs from Rust's, but the layout matches.

## Go wrapper (`tokenizer.go`)

- `Encode` and `EncodeWithOptions` call `C.encode_with_len` with the direct-argument `MelodyStr` (no `C.CString`) and read `BufferWithLen`. Tokens come from `C.GoStringN`.
- `Decode` calls `C.decode_with_len` and uses `C.GoStringN` plus `melody_str_free`.
- **Public Go signatures stay the same**, so blobheart and Dory only need a version bump. Invalid UTF-8 comes back as an empty result, and a tokenizer encode or decode error still aborts the process, both exactly as today.
- Keep the existing `len == 0 → nil` / `Encoding{}` behaviour for a truly empty encoding. After this fix, a NUL-only input is encoded as real tokens instead of being treated as empty.
- `FromBytesWithTruncation`: pass `C.size_t(maxLen)`.

## Done when

- Go tests in a new `gobindings/tokenizers/tokenizer_test.go` (see Phase 5) show that `"\x00abc"`, `"ab\x00c"`, `"abc\x00"` and `"\x00"` encode to the same IDs as a pure-Rust `Tokenizer::encode` on the same input, and that `Decode(Encode(s))` round-trips NULs on a tokenizer that preserves them.
- `release/main.go` still builds and runs.
