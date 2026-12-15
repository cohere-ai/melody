# PTS-9549: Fix NUL truncation at the melody C boundary

## Problem

Every string that crosses the Go/Rust boundary in melody is a NUL-terminated `char*`.

- **Go to Rust:** Go copies strings with `C.CString` (which keeps interior NULs) and Rust reads them with `CStr::from_ptr`, which stops at the first NUL. Everything after a NUL is silently dropped.
- **Rust to Go:** Rust builds strings with `CString::new`, which rejects interior NULs, and Go reads them with `C.GoString`, which stops at the first NUL.

Embed v4 impact (the reason for the ticket): `tokenizers.encode` truncates input at the first NUL even with `truncate=NONE`. A leading NUL produces an empty encoding. Alone, that gives a 400; in a batch with non-empty texts, it gives an all-zero vector. This has been the behaviour since about May 2023, on every Embed v4 container and the public API.

The same class of bug exists in the templating, filter (streaming output parser) and vision C interfaces in `src/ffi.rs`:

- Rendered prompts containing a NUL are replaced by the literal text `"result contained null bytes"` and returned as a **success**.
- Filter outputs containing a NUL panic. The panic is caught, but the token is lost and the content leaks into the error message.
- Vision outputs containing a NUL silently become `""`.

## Goal

Pass every user-controlled string across the C boundary as pointer plus byte length, in both directions, so NUL is ordinary data. Fix this in melody rather than patching NUL out of individual Dory fields.

## Non-goals

- **Python binding (`src/python_ffi.rs`):** it uses Rust strings directly and is unaffected.
- **Changing what NUL means downstream:** NUL is passed through faithfully (Q6).
- **Generating headers with cbindgen, or adding layout tests** (Q8).
- **Changing tokenizer behaviour for invalid UTF-8** (Q5).
- **Removing the deprecated symbols:** that happens in a later release.

## Decisions so far

See `ANSWERS_001.md`.

- **All C interfaces are changed additively** (Q1, Q4). New length-aware symbols and structs are added, all named with a `_with_len` / `WithLen` suffix (Q12). Examples: `encode_with_len`, `melody_render_cmd4_with_len`, `CMessageWithLen`. The new tokenizer symbols stay unprefixed, matching the existing `encode` / `decode` (Q13). The old ones stay as deprecated wrappers over shared internals, and the Go wrappers switch to the new symbols. The reason: blobheart pins the Go module (`go.mod`) and the static library (`Makefile` `MELODY_VERSION`) separately. With additive symbols, a version mismatch either fails loudly at link time or keeps working, instead of silently corrupting memory.
- **Scope:** the tokenizer plus every user-controlled string path in the templating, filter and vision C interfaces (Q2).
- **Invalid UTF-8 in tokenizer input:** keep today's empty-encoding behaviour (Q5).
- **NUL in rendered prompts:** pass it through byte-for-byte (Q6).
- **Delivery:** one PR, one release (Q7).
- **Headers:** edited by hand; no layout tests, no cbindgen (Q8). Of the existing `tokenizers.h` mismatches, only `max_len` is fixed (Q17).
- **Communication:** no customer communication for the embedding change (Q9).
- **Deprecated symbols:** remove them in the first minor release after blobheart is on `0.16.x`, via a follow-up ticket (Q10).
- **Tokenizer construction failures:** Go's `FromBytes` / `FromBytesWithTruncation` / `FromFile` return a real `error` when Rust returns NULL after a caught panic (Q11).
- **Tokenizer encode/decode failures:** keep today's behaviour, where a tokenizer error aborts the process. `BufferWithLen` has no error field (Q15, Q16).

Status: **planning closed; ready to execute.**

## Chapters

| File | Content |
|---|---|
| `PLAN_01_string_abi.md` | Shared pointer-plus-length string types and helpers in Rust, the C header and Go |
| `PLAN_02_tokenizer.md` | Tokenizer `encode` / `decode` / token strings, construction panic safety, `max_len` header fix |
| `PLAN_03_ffi_inputs.md` | Go-to-Rust strings in filter, vision and templating |
| `PLAN_04_ffi_outputs.md` | Rust-to-Go strings in filter, render and vision results |
| `PLAN_05_tests_release.md` | Tests, smoke test, version bump, release and downstream rollout |

## Key facts that shape the design

- Both headers, `gobindings/melody.h` and `gobindings/tokenizers/tokenizers.h`, are **hand-written**. Every ABI change has to be mirrored by hand in Rust, the header and Go.
- The Go bindings and `libcohere_melody.a` ship together from this repo. The release artifact is one static archive per platform, containing both the main and the tokenizer C interfaces. Go consumers link it through a hard-coded cgo path.
- `src/ffi.rs` wraps every C function that can panic in `catch_unwind`. `src/tokenizers.rs` has **no** panic protection, so on Rust 1.81+ a panic there aborts the process.
- **Toolchains:** Go 1.25 (`go.mod`), so `unsafe.StringData` is available. Rust edition 2024, stable toolchain, unwinding panics.
- **Release:** bumping `version` in `Cargo.toml` on `main` makes CI create GitHub release `vX.Y.Z`, which builds the Go static libraries and the Python wheels. The current version is `0.15.4`.
- **Test gap:** there are no direct tests of the tokenizer C interface (no Go tests in `gobindings/tokenizers/`, no Rust tests in `src/tokenizers.rs`).
