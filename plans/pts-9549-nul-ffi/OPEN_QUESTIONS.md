# Open questions, round 1

## Q4. ABI strategy for `src/ffi.rs` (templating, filter, vision)

Q1 chose "new symbols, old ones deprecated" for the tokenizer. The `ffi.rs` interface is much wider: about 15 struct fields and 6 functions change, including output structs that Rust allocates. Its only known consumer is the Go binding in this repo, and the two are released together as one `.a` plus Go module.

- a. **Change in place** (recommended): change the `ffi.rs` structs and functions to `MelodyStr` / `MelodyOwnedStr` directly, update `melody.h` and Go in the same PR, and bump to `0.16.0`. This is the smallest surface and avoids duplicating every struct. The cost is that C callers outside this repo break (none are known).
- b. **Add `_v2` symbols and structs**, keeping the old ones as deprecated, the same as the tokenizer. Fully compatible, but nearly doubles `ffi.rs`, and the duplicated structs have to be mirrored by hand in `melody.h`.
- c. **Additive length fields**: keep the `char*` fields and append `size_t *_len` fields at the end of each struct. Old readers keep working, but the layout gets awkward and is easy to get wrong in a hand-written header.

## Q5. Invalid UTF-8 in tokenizer input

Today invalid UTF-8 silently returns an empty encoding, which leads to the same 400 or zero-vector symptom as a leading NUL. Go strings decoded from JSON are already valid UTF-8, because `encoding/json` replaces bad bytes with U+FFFD, so this mostly affects non-JSON callers.

- a. **Lossy** (recommended): replace invalid sequences with U+FFFD and encode. This matches what JSON decoding already does upstream and keeps the Go API unchanged.
- b. **Error**: return an error in `BufferV2.error`, and add a new Go method (e.g. `EncodeE`) that returns `error`, because the current `Encode` has no error return. Dory would have to adopt the new method to benefit.
- c. **Keep today's behaviour** (an empty encoding).

## Q6. What should templating do with a NUL in user content once it reaches the rendered prompt?

After the fix, a NUL in message content or a document passes faithfully into the prompt sent to the model. Today the render instead "succeeds" with the literal text `"result contained null bytes"`.

- a. **Pass it through** byte-for-byte (recommended; it matches the ticket's "fix at the boundary" intent, and the tokenizer then handles NUL like any other byte).
- b. **Strip NUL** during rendering.
- c. **Reject**: return a render error, so the API returns 400.

## Q7. PR structure and release cadence

- a. **Two PRs** (recommended): PR A has Phases 1 and 2 (string types plus the tokenizer) and its own release, which unblocks Embed v4 container rebuilds quickly. PR B has Phases 3 and 4 (the `ffi.rs` paths) and a second release.
- b. **One PR** with everything and a single release.
- c. **Three PRs**: tokenizer, then `ffi.rs` inputs, then `ffi.rs` outputs.

## Q8. Header maintenance

Both C headers are hand-written and have already drifted from Rust:

- `Buffer.tokens`, `Buffer.len` and `max_len` in `tokenizers.h`;
- `CToolCall.parameters` vs `parameters_json` in `melody.h`.

This change adds several new structs.

- a. **Fix by hand in this work, and add Rust layout tests** (recommended): assert `size_of`/`align_of`/`offset_of!` for every `#[repr(C)]` struct, and add a Go test comparing `unsafe.Sizeof`/`unsafe.Offsetof` with the same constants.
- b. **Introduce cbindgen** as part of this work to generate both headers.
- c. **Fix by hand only**, with no layout tests.

## Q9. Communicating the embedding change

Inputs containing NUL will produce different, correct embeddings after rollout. Embeddings that customers stored since about May 2023 for such inputs reflect the truncated text.

- a. **Engineering owns only the fix**; flag it to product and support in the PR and the Linear ticket, and let them decide on an announcement (recommended).
- b. **Draft a changelog entry or customer note** as part of this work.
- c. **No communication needed.**
