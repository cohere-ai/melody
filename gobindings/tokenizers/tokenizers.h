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

struct Buffer {
  uint32_t *ids;
  uint32_t *type_ids;
  uint32_t *special_tokens_mask;
  uint32_t *attention_mask;
  char *tokens;
  size_t *offsets;
  uint32_t len;
};

/* Like Buffer, but tokens are MelodyStr (may contain NUL). Every array holds
 * len entries, except offsets, which holds 2 * len (start, end) pairs. */
typedef struct BufferWithLen {
  uint32_t *ids;
  uint32_t *type_ids;
  uint32_t *special_tokens_mask;
  uint32_t *attention_mask;
  MelodyStr *tokens;
  size_t *offsets;
  size_t len;
} BufferWithLen;

/* Construction functions return NULL on failure. */
void *from_bytes(const uint8_t *config, uint32_t len, const struct TokenizerOptions *options);

void *from_bytes_with_truncation(const uint8_t *config, uint32_t len, size_t max_len, uint8_t direction);

void *from_file(const char *config);

/* Deprecated: truncates message at the first NUL. Use encode_with_len. */
struct Buffer encode(void *ptr, const char *message, const struct EncodeOptions *options);

/* An absent message encodes as the empty string; invalid UTF-8 yields an
 * empty buffer. Free the result with free_buffer_with_len. */
BufferWithLen encode_with_len(void *ptr, MelodyStr message, const struct EncodeOptions *options);

/* Deprecated: returns NULL if the decoded text contains NUL. Use
 * decode_with_len. */
char *decode(void *ptr, const uint32_t *ids, uint32_t len, bool skip_special_tokens);

/* Free the result with melody_str_free. */
MelodyStr decode_with_len(void *ptr, const uint32_t *ids, uint32_t len, bool skip_special_tokens);

uint32_t vocab_size(void *ptr);

void free_tokenizer(void *ptr);

/* Deprecated: pairs with encode. */
void free_buffer(struct Buffer buffer);

void free_buffer_with_len(BufferWithLen buffer);

/* Deprecated: pairs with decode. */
void free_string(char *string);
