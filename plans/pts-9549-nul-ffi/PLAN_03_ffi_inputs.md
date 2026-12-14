# Phase 3: Go-to-Rust strings in filter, vision and templating

Files: `src/ffi.rs`, `gobindings/melody.h`, `gobindings/ffi.go`, `gobindings/options.go`, `gobindings/filter.go`, `gobindings/vision.go`.

The ABI strategy for this phase (new `_v2` symbols, changes in place, or additive changes) is an open question. The field list below applies whichever is chosen. Unless noted, line numbers refer to `src/ffi.rs` and `gobindings/ffi.go` at commit `2068555`.

## Inputs that change from `const char*` to `MelodyStr`

### Function arguments (Go passes them directly, no copy)

| C function | Argument | Rust line | Go line | Notes |
|---|---|---|---|---|
| `melody_filter_write_decoded` | `decoded_token` | 700 | 245 | Model output, called on every token. Highest priority in this phase. |
| `melody_parse_vision_generation` | `text` | 1811 | `vision.go` 73 | Keep strict UTF-8: it currently returns an error on invalid UTF-8. |
| `melody_parse_truncated_vision_generation` | `text` | 1844 | `vision.go` 73 | Same as above. |
| `melody_filter_options_remove_token` | `token` | 639 | 203 | |

### Arrays of strings (copied into C memory)

| C function | Argument | Rust line | Go line |
|---|---|---|---|
| `melody_filter_options_with_inclusive_stops` | `stops[]` → `const MelodyStr*` | 595 | 171 |
| `melody_filter_options_with_exclusive_stops` | `stops[]` | 619 | 188 |

### Struct fields in the templating option structs (copied into C memory)

| Struct.field | Rust line | Go line | Absent allowed? |
|---|---|---|---|
| `CContent.text` | 1391 | 768 | Yes (`""` → absent) |
| `CContent.thinking` | 1392 | 771 | Yes (`""` → absent) |
| `CImage.template_placeholder` | 1357 | 778 | |
| `CToolCall.id` / `.name` / `.parameters` | 1401–1404 | 811–813 | Today these are dereferenced without a null check; add one. |
| `CMessage.tool_call_id` | 1482 | 901 | Yes (`""` → absent) |
| `CFilterCitation.text` (input) | 1444 | 864 | |
| `CTool.name` / `.description` | 1344, 1346 | 740–741 | Today these are dereferenced without a null check; add one. |
| `dev_instruction` | 1534, 1625 | 974, 1047 | |
| `platform_instruction` (cmd4/5) | 1626 | 1050 | |
| `response_prefix` | 1543, 1629 | 977, 1053 | |
| `json_schema` | 1544, 1630 | 980, 1056 | |
| `template_id` | 1548, 1634 | 971, 1044 | Internal, but convert for consistency. |
| `template` / `template_jinja` | 1561–1562, 1644–1645 | 951–952, 1027–1028 | Internal. Replace `to_str().unwrap()` with a returned error, and add a null check. |

The existing per-field UTF-8 behaviour is kept: `to_string_lossy` fields stay lossy, and `to_str` fields stay strict but return errors instead of unwrapping.

## Fields that need no change

These JSON fields already survive NUL: Go's JSON encoders escape NUL as `\u0000`, and serde_json decodes it back.

- `CTool.parameters_json`
- `CContent.document_json`
- `documents_json[]`
- `additional_template_fields_json`
- `escaped_special_tokens_json`

Add one test that proves a NUL inside a document reaches the rendered prompt. This depends on Phase 4 for the output side.

## Header drift to fix

`melody.h` calls the field `CToolCall.parameters`, while Rust calls it `parameters_json`. The layout matches, so this is a rename for clarity only.

## Done when

- No `CStr::from_ptr` remains on any user-controlled input in `src/ffi.rs`. Remaining uses are internal only and justified in the review.
- The Go tests in Phase 5 cover NUL in a stop sequence, a decoded token, vision text, message content, a tool call argument and the preamble.
