# Phase 4: Rust-to-Go strings in filter, render and vision results

Files: `src/ffi.rs`, `gobindings/melody.h`, `gobindings/ffi.go`, `gobindings/vision.go`.

Following Q4, these changes go only into the new `WithLen` output structs, returned by the `_with_len` functions from Phase 3:

- `CAggregatedResultResponseWithLen` (and its nested result, tool-call, parameter, citation and search-query structs);
- `CRenderResultWithLen`;
- `CVisionGenerationResponseWithLen`.

Each gets its own `_with_len` free function. The old structs and old free functions stay as they are.

## Outputs that become `MelodyStr` in the WithLen structs

| C function | Struct.field | Rust line | Go line | Today, on NUL |
|---|---|---|---|---|
| `melody_render_cmd3/4/5` | `CRenderResult.result` | 1682, 1726, 1774 | 991, 1075, 1100 | **The whole prompt is replaced by `"result contained null bytes"` and returned as a success.** Most severe output bug. |
| filter write/flush | `CAggregatedResult.content` / `.reasoning` | 744, 748 | 304, 308 | Caught panic: token lost, NUL content leaks into the error |
| filter write/flush | `CAccumulatedToolCall.id` / `.name` / `.arguments` | 773–775 | 318–320 | Caught panic |
| filter write/flush | `CFilterToolParameter.name` / `.value_delta` | 763–764 | 289–290 | Caught panic |
| filter write/flush | `CFilterCitation.text` | 832 | 353 | Caught panic |
| filter write/flush | `CSearchQueryDelta.text` | 807 | 340 | Caught panic |
| vision parse (both) | `CVisionSegment.text`, `CVisionElement.element_type` / `.description` / `.title` / `.html` | 1906, 1928–1932 | `vision.go` 119–153 | Silently `""` (`c_string_or_empty`, line 1870) |

Every new `*_with_len` free function must free these fields with `MelodyStr::free` (using the stored length), not `CString::from_raw`. Rendered prompts containing NUL are returned byte-for-byte (Q6).

## Error strings

`*.error` fields: `CAggregatedResultResponse.error`, `CRenderResult.error` and `CVisionGenerationResponse.error`. They come from the panic helpers at lines 69, 99 and 127, and from the error paths at 1691, 1735, 1783 and 1861. These are internal messages and can stay `char*`. Two fixes:

- Stop including user content in panic messages. The `NulError` Debug output currently dumps the full content as a byte array. Once outputs no longer go through `CString::new`, those panics go away. As a fallback, still sanitise the message with `replace('\0', "\\0")` before calling `CString::new`, so error text is never lost.
- Leave `c_string_or_empty` and the `"... contained null bytes"` fallbacks for error strings only. Remove them from data paths.

## Go readers

- Replace `C.GoString(x)` with the Phase 1 helper `fromMelodyStr(C.struct_MelodyStr) string`, which uses `C.GoStringN`.
- Keep today's nil/empty semantics where Go distinguishes them. For example, `cResult.content != nil` currently decides whether `Content` is set; it becomes `ptr != NULL`. This works because Rust emits NULL only for absent fields (`MelodyStr::from_opt_string(None)`); an empty-but-present string has a non-null `ptr` with `len` 0 (Phase 1).

## Done when

- No `_with_len` function builds a data field with `CString::new`.
- Go tests show that a rendered prompt containing a NUL (from message content and from a document) comes back byte-for-byte, and that a filter fed a NUL-containing decoded token returns it in `Content` without an error.
