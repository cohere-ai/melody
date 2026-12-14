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

  Also call the deprecated `encode` and assert its behaviour is unchanged (it still truncates; that is documented legacy behaviour).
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
- The suggested version depends on the ABI-strategy question:
  - purely additive symbols (old ones deprecated): `0.15.5`, or `0.16.0` to signal the new API surface;
  - in-place changes to the `ffi.rs` structs: `0.16.0`, because C callers outside this repo would break. Go callers are unaffected once they are rebuilt together.
- Python wheels are rebuilt automatically. They are unaffected functionally.

## Downstream rollout (outside this repo; listed so nothing is missed)

1. **Dory:** bump the melody Go module and the matching `libcohere_melody.a` (from the release tarball at `target/release/`).
2. **Rebuild and roll out every Embed v4 container** and the public API path.
3. **Verify in staging:**
   - a single `"\x00hello"` input returns 200 with a non-zero vector;
   - a batch `["hello", "\x00hello"]` gives a non-zero second vector;
   - `"hello\x00world"` gives a different embedding from `"hello"`.
4. **Communicate the behaviour change:** inputs with NULs will now produce different (correct) embeddings from before. Customers who stored embeddings of NUL-containing text since May 2023 have embeddings of the truncated text. Product and support should decide whether to announce this.
5. Chat and generation services that use the templating and filter interfaces pick up the fix when they bump melody. No API change is expected for them.

## PR structure

This depends on the PR-split open question. The default proposal:

- **PR A:** Phase 1 and Phase 2 plus the version bump. This unblocks Embed v4 quickly.
- **PR B:** Phases 3 and 4 plus a follow-up version bump.
