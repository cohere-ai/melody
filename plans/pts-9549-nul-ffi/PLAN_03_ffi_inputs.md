# Phase 3: Go-to-Rust strings in filter, vision and templating

Files: `src/ffi.rs`, `gobindings/melody.h`, `gobindings/ffi.go`, `gobindings/options.go`, `gobindings/filter.go`, `gobindings/vision.go`.

## ABI strategy (Q4: additive)

Every C function and struct below gets a `_with_len` counterpart, and the existing ones are kept unchanged and marked deprecated.

| Area | Existing (kept, deprecated) | New |
|---|---|---|
| Filter | `melody_filter_options_with_inclusive_stops`, `melody_filter_options_with_exclusive_stops`, `melody_filter_options_remove_token`, `melody_filter_write_decoded`, `melody_filter_flush_partials` | Each gets a `_with_len` suffix and takes or returns the new string types |
| Vision | `melody_parse_vision_generation`, `melody_parse_truncated_vision_generation` | Both get a `_with_len` suffix |
| Templating | `melody_render_cmd3`, `melody_render_cmd4`, `melody_render_cmd5` | `melody_render_cmd3_with_len` / `cmd4_with_len` / `cmd5_with_len`, taking `CRenderCmd3OptionsWithLen` / `CRenderCmd4OptionsWithLen` |
| Nested structs | `CMessage`, `CContent`, `CImage`, `CToolCall`, `CTool`, `CFilterCitation` (input) | A `...WithLen` counterpart for each one that carries a changed string field |
| Output structs | (see `PLAN_04_ffi_outputs.md`) | `WithLen` counterparts plus matching `_with_len` free functions |

Ways to keep the duplication small:

- **Rust:** the old and new C functions convert their C inputs into the same internal Rust types (`Vec<Message>`, `RenderOptions`, etc.) and call one shared implementation. Only the thin conversion layer is duplicated. Old functions keep reading `CStr::from_ptr` exactly as today, which deliberately preserves their legacy truncation.
- **Header:** add the `WithLen` structs to `melody.h` in a clearly marked `/* _with_len: strings are pointer + byte length, may contain NUL */` section, and add a `/* deprecated: use *_with_len */` comment to the old declarations.
- **Go:** switch every wrapper to the `_with_len` symbols and keep the public Go API unchanged. Builder code that fills C structs (e.g. `ffi.go` 715–1056) changes from `C.CString` to the C-memory copy helper from Phase 1, writing into the `WithLen` structs.

Unless noted, line numbers refer to `src/ffi.rs` and `gobindings/ffi.go` at commit `2068555`.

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

## Field naming in `CToolCallWithLen`

`melody.h` calls the third field of the old `CToolCall` `parameters`, while Rust calls it `parameters_json`. Fields are matched by position, so this is harmless, and the old struct is left untouched (Q18). The new `CToolCallWithLen` names the field `parameters_json` in both the header and Rust, so the mismatch doesn't carry over into the new code.

## Done when

- No `_with_len` function reads a user-controlled input with `CStr::from_ptr`. Deprecated functions keep their existing behaviour.
- The Go bindings no longer call any deprecated symbol. Grep `gobindings/` for the old names to confirm.
- The Go tests in Phase 5 cover NUL in a stop sequence, a decoded token, vision text, message content, a tool call argument and the preamble.
