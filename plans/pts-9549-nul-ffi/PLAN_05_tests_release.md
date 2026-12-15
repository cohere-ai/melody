# Phase 5: Tests, release and rollout

## Tests

### Rust (`cargo test --all-features`, run in CI by `rust-ci.yml`)

- `src/ffi_str.rs` unit tests (Phase 1).
- A new `#[cfg(test)]` module in `src/tokenizers.rs` that calls `encode_with_len` / `decode_with_len` through their C signatures on `tokenizers/data/multilingual+255k+bos+eos+sptok+fim+agents3.json` and compares the IDs with `Tokenizer::encode` on the same `&str`. Inputs:
  - `"\0"`
  - `"\0abc"`
  - `"ab\0c"`
  - `"abc\0"`
  - `"\0\0"`
  - `""`
  - invalid UTF-8 bytes
  - a long text with a NUL past the truncation length

  Invalid UTF-8 must still produce an empty encoding through `encode_with_len` (Q5).
- Tests in `src/ffi.rs` that call the extern functions directly with NUL inputs, and assert the outputs and `*_free` under Miri (if feasible) or at least ASan in CI (optional).

### Go (`make golang-bindings-test`, run in CI by `go-bindings-ci.yaml`)

- **New file `gobindings/tokenizers/tokenizer_test.go`** (there are currently no tests there):
  - the NUL cases above, run through `Encode`, `EncodeWithOptions(WithReturnAllAttributes())` and `Decode`;
  - a batch-shaped test: encode `["hello", "\x00hello"]` and assert the second result is non-empty and differs from encoding `""`;
  - check that the offsets index into the original string correctly across a NUL.
- Additions to `filter_test.go`, `templating_test.go` and `vision_test.go` for each path in Phases 3 and 4.
- Run with `-race` locally. CI omits `-race`; consider adding it.

### Smoke test

Update `release/main.go` if the Go tokenizer API changes. The default plan is to keep signatures unchanged, so no update should be needed. Optionally add a NUL encode check there so every release build exercises it.

## Version and release

- Bump `version` in `Cargo.toml` and update `Cargo.lock`, inside the PR, following the convention from #140, #152 and #165. Merging to `main` triggers `auto-release.yml`, which creates `vX.Y.Z` and in turn runs `go-lib-release.yml` (static libraries for 4 platforms) and `python-build-wheels.yml`.
- Version: **`0.16.0`**. The ABI is purely additive (Q4), but the new `_with_len` surface and the Go wrappers' behaviour change (NUL is no longer truncated) warrant a minor bump. Old C callers keep working.
- Python wheels are rebuilt automatically. They are unaffected functionally.

## Downstream rollout (outside this repo; listed so nothing is missed)

1. **blobheart (contains Dory):** bump **both** melody pins in the same PR:
   - `go.mod`: `github.com/cohere-ai/melody v0.16.0`;
   - `Makefile`: `MELODY_VERSION = v0.16.0`. The `${MELODY_LIBRARY_PATH}: Makefile` rule re-downloads the static library.

   With additive symbols, a mismatch fails loudly at link time (new Go, old `.a`) or keeps working (old Go, new `.a`); it never silently corrupts memory. Still, check that the renovate PR updates both pins together. Both carry the same `depName`.
2. **Rebuild and roll out every Embed v4 container** and the public API path.
3. **Verify in staging:**
   - a single `"\x00hello"` input returns 200 with a non-zero vector;
   - a batch `["hello", "\x00hello"]` gives a non-zero second vector;
   - `"hello\x00world"` gives a different embedding from `"hello"`.
4. Chat and generation paths in blobheart (`go/dory/pkg/chat/templating/melody.go`, `go/pkg/lib/stream/melody_filter.go`, vision) pick up the fix through the same bump. No source changes are expected, because the public Go API is unchanged.
5. No customer communication is planned (Q9).
6. **blobheart follow-up (Q15):** in `go/pkg/tokenizers/hf_tokenizer.go`, return a clear error (surfaced as a 400 such as "tokenization failed") when the input text is non-empty but the encoding has no tokens. This makes the remaining silent-empty cases loud (invalid UTF-8, a caught tokenizer panic) without changing melody's Go API. It is a separate blobheart PR and can ship alongside the melody bump.
7. Open a follow-up Linear ticket to remove the deprecated symbols and structs in the first minor release after blobheart is on `0.16.x` (Q10).

## PR structure

One PR on `jasonozuzu/pts-9549-fix-nul-truncation-at-the-melody` containing Phases 1–5 and the version bump (Q7). Suggested commit order, so it can be reviewed commit by commit:

1. The `ffi_str` types and helpers, plus the header additions.
2. Tokenizer `*_with_len` symbols, panic safety, `tokenizers.h` drift fixes, the Go wrapper switch and tokenizer tests.
3. `ffi.rs` `_with_len` inputs (filter, vision, templating), the `melody.h` `...WithLen` structs and the Go switch.
4. `ffi.rs` `_with_len` outputs and free functions, the Go readers, and tests.
5. The version bump to `0.16.0` and `Cargo.lock`.
