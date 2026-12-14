# Open questions, round 2

## Q10. When should the deprecated symbols be removed?

The old `encode` / `decode` and the non-`_v2` `ffi.rs` functions and structs stay in `0.16.0`. They keep the legacy truncation behaviour.

- a. **Remove them in the first minor release after blobheart is running on `0.16.x`** (e.g. `0.17.0`), tracked by a follow-up Linear ticket (recommended). This limits how long `ffi.rs` and `melody.h` carry duplicated structs.
- b. **Keep them indefinitely.**
- c. **Decide later**, with no ticket.

## Q11. Should Go's `FromBytes` / `FromBytesWithTruncation` / `FromFile` report tokenizer-construction failures as errors?

Today a bad tokenizer config, or an invalid truncation direction, panics inside Rust and **aborts the whole process**. With the planned `catch_unwind`, the Rust side returns NULL instead.

- a. **Yes**: the Go wrappers return a non-nil `error` when Rust returns NULL (recommended). The signatures already include `error`, so callers just start receiving real errors instead of crashing.
- b. **Still panic in Go** on NULL, keeping crash semantics but with a clear message.
- c. **Leave construction functions out of scope.**
