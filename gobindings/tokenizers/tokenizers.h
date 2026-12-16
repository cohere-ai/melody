#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* Length-delimited strings (mirror ffi_str.rs; keep in sync with the copy in
 * ../melody.h).
 * Pointer + byte length. May contain NUL; not NUL-terminated.
 * ptr == NULL means "absent"; non-NULL ptr with len == 0 means "empty".
 * Inputs (arguments): owned by the caller, only read by melody.
 * Outputs (return values, result structs): owned by melody, released via the
 * matching melody free function. */
typedef struct MelodyStr {
  const uint8_t *ptr;
  size_t len;
} MelodyStr;

/* Releases a standalone string returned by melody. Only for strings returned
 * by melody; never for inputs. */
void melody_str_free(MelodyStr s);

struct EncodeOptions {
  bool add_special_token;
  bool return_type_ids;
  bool return_tokens;
  bool return_special_tokens_mask;
  bool return_attention_mask;
  bool return_offsets;
};

struct TokenizerOptions {
  bool encode_special_tokens;
};

/* Every array holds len entries, except offsets, which holds 2 * len
 * (start, end) pairs. */
struct Buffer {
  uint32_t *ids;
  uint32_t *type_ids;
  uint32_t *special_tokens_mask;
  uint32_t *attention_mask;
  MelodyStr *tokens;
  size_t *offsets;
  size_t len;
};

void *from_bytes(const uint8_t *config, uint32_t len, const struct TokenizerOptions *options);

void *from_bytes_with_truncation(const uint8_t *config, uint32_t len, size_t max_len, uint8_t direction);

void *from_file(const char *config);

/* The functions that carry text end in _with_len. They replace char*
 * functions that had the same name without the suffix, so bindings built for
 * the other version of the library fail to link instead of misreading memory. */

/* An absent message encodes as the empty string; invalid UTF-8 yields an
 * empty buffer. Free the result with free_buffer_with_len. */
struct Buffer encode_with_len(void *ptr, MelodyStr message, const struct EncodeOptions *options);

/* Free the result with melody_str_free. */
MelodyStr decode_with_len(void *ptr, const uint32_t *ids, uint32_t len, bool skip_special_tokens);

uint32_t vocab_size(void *ptr);

void free_tokenizer(void *ptr);

void free_buffer_with_len(struct Buffer buffer);
