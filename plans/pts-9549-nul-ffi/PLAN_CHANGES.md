# Changes from the plan made during implementation

## Generic Rust structs instead of duplicated ones (Phases 3 and 4)

The plan expected separate `...WithLen` Rust structs, with only the conversion layer duplicated. Instead, each affected `#[repr(C)]` struct in `src/ffi.rs` is generic over its string type (`CMessageT<S>`, `CRenderResultT<S>`, ...), and type aliases give both C names (`CMessage = CMessageT<*const c_char>`, `CMessageWithLen = CMessageT<MelodyStr>`). Two traits, `InputStr` and `OutputStr`, are implemented for `char*` and `MelodyStr`. Each pair of old and new `extern "C"` functions is now a thin wrapper over one generic implementation, so there is no duplicated conversion or free code.

The legacy behaviours are kept explicitly where they differ:

- Filter outputs: NUL panics (caught, then returned as an error).
- Rendered prompts: replaced by `"result contained null bytes"`.
- Vision strings: become empty.

`melody.h` still declares separate, hand-written `WithLen` structs, as planned.

Side effect: on the Rust side, the deprecated `CMessage.citations` is typed `CFilterCitationT<*const c_char>`, while filter results use `CFilterCitation` (`*mut c_char`). Both have the same C layout. Nothing outside `ffi.rs` uses these types.

Because inputs and outputs share these structs, Phases 3 and 4 landed in one commit instead of two.

## Deprecated functions keep their exact behaviour

The `char*` implementations of `InputStr` / `OutputStr` reproduce the old code paths, quirks included:

- Required string fields are read without a null check.
- Templates are read with `to_str().unwrap()`.
- A NUL in a filter output panics with the original `NulError` message.
- Error messages containing NUL are replaced by the original fixed fallback text.

Only the `_with_len` path differs:

- Absent required fields read as `""`.
- Invalid UTF-8 templates return an error naming the field.
- NULs in error messages are escaped as `\0`.

The plan's suggestion to stop including user content in panic messages therefore applies only to the new path. The new path never builds a `char*` from content, so it can't produce such a panic.

## Tokenizer (Phase 2)

- The Go `Encode`/`EncodeWithOptions` now free the buffer even when it is empty. Previously an empty `Buffer` was never freed, a small leak.
- Q11 is reverted to keep the change additive: the construction functions (`from_bytes`, `from_bytes_with_truncation`, `from_file`, `vocab_size`) still abort on failure, and the Go `From*` wrappers are unchanged.
- The Rust NUL test checks only that NUL encodes to at least one token without special tokens. The multilingual tokenizer adds BOS only, so the original "two special tokens" assumption was wrong.

## Not done (optional in the plan)

- Miri/ASan runs of the FFI tests.
- A NUL smoke check in `release/main.go`.
- Adding `-race` to the Go CI.
