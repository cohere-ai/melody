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

## Small behaviour changes in the shared paths (old and new functions)

- Null string fields that used to be dereferenced unchecked (`CTool.name`/`description`, `CToolCall.*`, `CImage.template_placeholder`, stop entries) now read as `""`.
- A null `template` / `template_jinja` reads as "not set". Invalid UTF-8 in either returns an error result instead of panicking.
- The panic message for a NUL in a legacy filter output no longer includes the content (`NulError` used to dump it).
- Panic and error messages escape NUL as `\0` instead of being replaced by a fixed message.

## Tokenizer (Phase 2)

- The Go `Encode`/`EncodeWithOptions` now free the buffer even when it is empty. Previously an empty `Buffer` was never freed, a small leak.
- `FromFile` detects failure through the NULL return rather than cgo's errno, which was never set reliably.
- The Rust NUL test checks only that NUL encodes to at least one token without special tokens. The multilingual tokenizer adds BOS only, so the original "two special tokens" assumption was wrong.

## Not done (optional in the plan)

- Miri/ASan runs of the FFI tests.
- A NUL smoke check in `release/main.go`.
- Adding `-race` to the Go CI.
