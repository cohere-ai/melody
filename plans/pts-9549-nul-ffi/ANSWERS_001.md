# Answers, file 001

## Q1. How should the tokenizer's C `encode` entry point change?

- a. Add `encode_with_len` (and a decode that returns a length); keep the old symbols as deprecated.
- b. Change the signatures of `encode`/`decode` in place (breaks the C ABI).

**Answer: a.**

## Q2. What should this branch cover?

- a. Tokenizer `encode` + `decode` + token strings + an invalid-UTF-8 error + header fixes.
- b. Only the `encode` NUL truncation, as a minimal diff.
- c. The tokenizer plus the templating, parsing and vision C interface paths.

**Answer: c.**

## Q3. Implement now, or plan first?

- a. Implement now, with tests.
- b. Write it up as a plan first.

**Answer: b.** Planning session `pts-9549-nul-ffi`.

## Q4. ABI strategy for `src/ffi.rs` (templating, filter, vision)

- a. Change in place: switch the structs and functions to `MelodyStr` / `MelodyOwnedStr`, update `melody.h` and Go in the same PR, and bump to `0.16.0`.
- b. Add `_v2` symbols and structs, keeping the old ones as deprecated, the same as the tokenizer.
- c. Additive length fields: keep the `char*` fields and append `size_t *_len` fields to each struct.

**Answer: b**, add new methods. The user is concerned about breaking the Go callers in blobheart.

Follow-up investigation (blobheart at `~/Desktop/Repos/blobheart`) supports b:

- blobheart only imports the Go packages (`gobindings`, `gobindings/tokenizers`, `gobindings/orderedjson`). It never calls the C interface directly.
- blobheart pins melody in **two independent places**:
  - `go.mod`, which is currently `github.com/cohere-ai/melody v0.15.4`;
  - `Makefile`'s `MELODY_VERSION = v0.15.4`, which has a renovate annotation. The Makefile downloads `libcohere_melody.<os>-<arch>.tar.gz` from the GitHub release into `vendor/github.com/cohere-ai/melody/target/release/`.
- If those pins drift, in-place layout changes would link successfully and then silently corrupt memory. With additive symbols:
  - a new Go wrapper with an old `.a` fails loudly at link time (missing symbol);
  - an old Go wrapper with a new `.a` keeps working.

## Q5. Invalid UTF-8 in tokenizer input

- a. Lossy: replace with U+FFFD and encode.
- b. Error: return an error and add a new Go method that returns `error`.
- c. Keep today's behaviour (an empty encoding).

**Answer: c.**

## Q6. NUL in user content reaching the rendered prompt

- a. Pass it through byte-for-byte.
- b. Strip NUL during rendering.
- c. Reject with a render error (400).

**Answer: a.**

## Q7. PR structure and release cadence

- a. Two PRs: string types plus tokenizer first, then the `ffi.rs` paths.
- b. One PR with everything and a single release.
- c. Three PRs.

**Answer: b.**

## Q8. Header maintenance

- a. Fix by hand and add Rust/Go layout tests.
- b. Introduce cbindgen.
- c. Fix by hand only, with no layout tests.

**Answer: c.**

## Q9. Communicating the embedding change

- a. Flag it to product and support; they decide.
- b. Draft a changelog entry or customer note.
- c. No communication needed.

**Answer: c.**

## Q10. When should the deprecated symbols be removed?

- a. In the first minor release after blobheart is running on `0.16.x` (e.g. `0.17.0`), tracked by a follow-up Linear ticket.
- b. Keep them indefinitely.
- c. Decide later, with no ticket.

**Answer: a.**

## Q11. Should Go's `FromBytes` / `FromBytesWithTruncation` / `FromFile` report tokenizer-construction failures as errors?

- a. Yes: return a non-nil `error` when Rust returns NULL.
- b. Still panic in Go on NULL.
- c. Leave construction functions out of scope.

**Answer: a.**

Planning closed after round 2. The user confirmed the plan is ready to execute.

## Q12. Naming for the new length-aware C functions and structs (raised after planning closed)

- a. `_len` suffix, following GLib (`g_string_new_len`).
- b. `_with_len` suffix.
- c. `_v2` suffix, following SQLite and Linux system calls.
- d. A suffix now, then rename to plain names in 0.17.

**Answer: b**, applied everywhere: functions use `_with_len` and structs use `WithLen`. (The tokenizer prefix was briefly adopted, then reversed in Q13.)

Reasoning:

- Readability for melody's own maintainers matters more than outside precedent; GLib recognition doesn't help a Rust/Go team.
- `_v2` was rejected because it collides with the template names (`cmd4-v2`) and says nothing about what changed.
- The accepted cost is the double `with` on two option setters, e.g. `melody_filter_options_with_inclusive_stops_with_len`.

## Q13. Should the new tokenizer functions carry a `melody_tokenizer_` prefix?

- a. Yes, e.g. `melody_tokenizer_encode_with_len`, to namespace against symbol clashes with other C libraries. The existing exports (`encode`, `decode`, `from_bytes`, `free_buffer`, ...) are generic.
- b. No, keep them unprefixed like the existing tokenizer functions.

**Answer: b.** The new functions are `encode_with_len`, `decode_with_len` and `free_buffer_with_len`, and the struct is `BufferWithLen`.

Reasoning: no clash exists today (blobheart links no other tokenizer or cgo library), and keeping the prefix out keeps the PR focused and `tokenizers.h` consistent.

## Q14. One string type for both directions, or separate input and output types?

- a. Two types: `MelodyStr` (borrowed input) and `MelodyOwnedStr` (melody-allocated output).
- b. A single `MelodyStr` used both ways, with ownership determined by where it appears: inputs in arguments and option structs, outputs in return values and result structs, each with its own free function.

**Answer: b.** Simpler: half the types to keep in sync across two hand-written headers, and one Go conversion type. The risk of freeing an input is covered by the API structure and a header comment. Precedent: nginx `ngx_str_t`, upb `upb_StringView`.

## Q15. Does `BufferWithLen` need an `error` field, and how should encode failures surface?

- a. Keep the plan as is, without an error field: encode failures (invalid UTF-8, a caught panic) return an empty result, as today, and the process no longer aborts.
- b. Option a, plus blobheart detects "non-empty input, no tokens" and returns a clear 400.
- c. Add an `error` field plus a new error-returning Go method (e.g. `EncodeE`), and switch blobheart to it.

**Answer: a.** The user first chose b, then dropped the blobheart follow-up. The `error` field is dropped: Go's `Encode` has no error return, so the wrapper would discard it anyway. `BufferWithLen` differs from `Buffer` only in its token strings (`MelodyStr`) and its `len` (`size_t`).

## Q16. What should happen when the tokenizer fails while encoding (today the process aborts)?

- a. Catch the panic and return an empty result: no crash, but silent.
- b. Keep today's abort: don't catch panics in encode.
- c. Catch it, signal with `ids == NULL`, and have the Go wrapper panic so the HTTP server returns a 500 for that request only.

**Answer: b.** Applied to `decode_with_len` too, for consistency. Panic catching stays only on the construction functions (Q11).

## Q17. Which existing `tokenizers.h` mismatches should be fixed?

- a. Only `max_len` (`uint32_t` → `size_t`); drop the `Buffer.tokens`, `Buffer.len` and `add_special_token` fixes.
- b. None of them; only add the new declarations.
- c. All four.

**Answer: a.** The other three are harmless at runtime and sit on the deprecated `Buffer`, so fixing them is churn. `max_len` stays in active use (the Embed truncation path) and the fix is one line.

## Q18. Should the `CToolCall.parameters` (header) vs `parameters_json` (Rust) mismatch in `melody.h` be fixed?

- a. Leave the old struct alone, and name the field `parameters_json` in the new `CToolCallWithLen` on both sides.
- b. Also rename the old header field (which needs a Go change, for no runtime benefit).

**Answer: a.**
