#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// ============================================================================
// Length-delimited strings (mirror ffi_str.rs; keep in sync with the copy in
// tokenizers/tokenizers.h)
// ============================================================================

// Pointer + byte length. May contain NUL; not NUL-terminated.
// ptr == NULL means "absent"; non-NULL ptr with len == 0 means "empty".
// Inputs (arguments, option structs): owned by the caller, only read by melody.
// Outputs (result structs, return values): owned by melody, released via the
// matching melody free function.
typedef struct MelodyStr {
    const uint8_t* ptr;
    size_t len;
} MelodyStr;

// Releases a standalone string returned by melody. Only for strings returned
// by melody; never for inputs.
extern void melody_str_free(MelodyStr s);

// Text fields are MelodyStr. JSON fields and error messages stay
// NUL-terminated: JSON escapes NUL as \u0000. Optional strings are absent
// when ptr == NULL.
//
// The functions that carry text end in _with_len. They replace char*
// functions that had the same name without the suffix, so bindings built for
// the other version of the library fail to link instead of misreading memory.

// ============================================================================
// Templating enums and C-compatible types (mirror ffi.rs)
// ============================================================================

typedef enum {
    CRole_Unknown = 0,
    CRole_System = 1,
    CRole_User = 2,
    CRole_Chatbot = 3,
    CRole_Tool = 4,
} CRole;

typedef enum {
    CContentType_Unknown = 0,
    CContentType_Text = 1,
    CContentType_Thinking = 2,
    CContentType_Image = 3,
    CContentType_Document = 4,
    CContentType_Multipart = 5,
} CContentType;

typedef enum {
    CCitationQuality_Unknown = 0,
    CCitationQuality_Off = 1,
    CCitationQuality_On = 2,
} CCitationQuality;

typedef enum {
    CGrounding_Unknown = 0,
    CGrounding_Enabled = 1,
    CGrounding_Disabled = 2,
} CGrounding;

typedef enum {
    CSafetyMode_Unknown = 0,
    CSafetyMode_None = 1,
    CSafetyMode_Strict = 2,
    CSafetyMode_Contextual = 3,
} CSafetyMode;

typedef enum {
    CReasoningType_Unknown = 0,
    CReasoningType_Enabled = 1,
    CReasoningType_Disabled = 2,
} CReasoningType;

typedef struct {
    MelodyStr name;
    MelodyStr description;
    const char* parameters_json; // JSON string representing Map<String, Value>
} CTool;

typedef struct {
    MelodyStr template_placeholder;
} CImage;

typedef struct CContent CContent;

struct CContent {
    CContentType content_type;
    MelodyStr text;               // absent if None
    MelodyStr thinking;           // absent if None
    const CImage* image;          // null if None
    const char* document_json;    // null if None; JSON Map<String, Value>
    const CContent* multipart;    // null if None; array of content items
    size_t multipart_len;         // number of multipart items
};

typedef struct {
    MelodyStr id;
    MelodyStr name;
    MelodyStr parameters_json;
} CToolCall;

typedef struct {
    size_t tool_call_index;
    size_t* tool_result_indices;
    size_t tool_result_indices_len;
} CSource;

typedef struct {
    size_t start_index;
    size_t end_index;
    MelodyStr text;
    CSource* sources;
    size_t sources_len;
    bool is_thinking;
} CFilterCitation;

typedef struct {
    CRole role;
    const CContent* content;
    size_t content_len;
    const CToolCall* tool_calls;
    size_t tool_calls_len;
    MelodyStr tool_call_id; // absent if None
    const CFilterCitation* citations;
    size_t citations_len;
} CMessage;

typedef struct {
    const CMessage* messages;
    size_t messages_len;
    MelodyStr template_id;     // absent if None
    MelodyStr template;        // absent or empty: not set
    MelodyStr template_jinja;  // absent or empty: not set
    bool use_jinja;
    MelodyStr dev_instruction; // absent if None
    const char* const* documents_json;
    size_t documents_len;
    const CTool* available_tools;
    size_t available_tools_len;
    CSafetyMode safety_mode;
    bool has_safety_mode;
    CCitationQuality citation_quality;
    bool has_citation_quality;
    CReasoningType reasoning_type;
    bool has_reasoning_type;
    bool skip_preamble;
    MelodyStr response_prefix; // absent if None
    MelodyStr json_schema;     // absent if None
    bool json_mode;
    const char* additional_template_fields_json; // JSON BTreeMap<String, Value>
    const char* escaped_special_tokens_json;     // JSON BTreeMap<String, String>
} CRenderCmd3Options;

typedef struct {
    const CMessage* messages;
    size_t messages_len;
    MelodyStr template_id;          // absent if None
    MelodyStr template;             // absent or empty: not set
    MelodyStr template_jinja;       // absent or empty: not set
    bool use_jinja;
    MelodyStr dev_instruction;      // absent if None
    MelodyStr platform_instruction; // absent if None
    const char* const* documents_json;
    size_t documents_len;
    const CTool* available_tools;
    size_t available_tools_len;
    CGrounding grounding;
    bool has_grounding;
    CReasoningType reasoning_type;
    bool has_reasoning_type;
    MelodyStr response_prefix;      // absent if None
    MelodyStr json_schema;          // absent if None
    bool json_mode;
    const char* additional_template_fields_json;
    const char* escaped_special_tokens_json;
} CRenderCmd4Options;

// CMD5 uses the same option layout as CMD4; this typedef makes the binding
// intent explicit at call sites without duplicating the struct definition.
typedef CRenderCmd4Options CRenderCmd5Options;

// ============================================================================
// Templating FFI functions
// ============================================================================

typedef struct {
    MelodyStr result; // absent if error; returned byte-for-byte
    char* error;      // null if success
} CRenderResult;

extern CRenderResult* melody_render_cmd3_with_len(const CRenderCmd3Options* opts);
extern CRenderResult* melody_render_cmd4_with_len(const CRenderCmd4Options* opts);
extern CRenderResult* melody_render_cmd5_with_len(const CRenderCmd5Options* opts);
extern void melody_render_result_free_with_len(CRenderResult* res);

// ============================================================================
// Vision generation parsing (unary)
// ============================================================================

typedef enum {
    CVisionSegmentType_Text = 0,
    CVisionSegmentType_Element = 1,
} CVisionSegmentType;

typedef struct {
    int32_t top_left_x;
    int32_t top_left_y;
    int32_t bottom_right_x;
    int32_t bottom_right_y;
} CVisionBBox;


typedef struct {
    MelodyStr element_type;
    CVisionBBox* bbox;       // null if absent
    MelodyStr description;   // absent if absent
    MelodyStr title;         // absent if absent
    MelodyStr html;          // absent if absent
    bool truncated;          // true if recovered from a truncated generation
} CVisionElement;

typedef struct {
    CVisionSegmentType type_;
    MelodyStr text;          // set when type_ == Text
    CVisionElement* element; // set when type_ == Element
} CVisionSegment;

typedef struct {
    CVisionSegment* segments;
    size_t segments_len;
} CVisionGeneration;

typedef struct {
    CVisionGeneration* result; // null if error
    char* error;               // null if success
} CVisionGenerationResponse;

// text must be valid UTF-8.
extern CVisionGenerationResponse* melody_parse_vision_generation_with_len(MelodyStr text);
extern CVisionGenerationResponse* melody_parse_truncated_vision_generation_with_len(MelodyStr text);
extern void melody_vision_generation_free_with_len(CVisionGenerationResponse* res);

typedef struct CFilter CFilter;
typedef struct CFilterOptions CFilterOptions;

typedef struct {
    MelodyStr name;
    MelodyStr value_delta;
} CFilterToolParameter;

typedef struct {
    size_t index;
    MelodyStr id;
    MelodyStr name;
    MelodyStr arguments;
    CFilterToolParameter* processed_params;
    size_t processed_params_len;
} CAccumulatedToolCall;

typedef struct {
    size_t index;
    MelodyStr text;
} CSearchQueryDelta;

typedef struct {
    MelodyStr content;   // absent if none
    MelodyStr reasoning; // absent if none
    CAccumulatedToolCall* tool_calls;
    size_t tool_calls_len;
    CFilterCitation* citations;
    size_t citations_len;
    CSearchQueryDelta* search_queries;
    size_t search_queries_len;
} CAggregatedResult;

typedef struct {
    CAggregatedResult* result; // null if error
    char* error;               // null if success
} CAggregatedResultResponse;

// FilterOptions functions
extern CFilterOptions* melody_filter_options_new();
extern void melody_filter_options_free(CFilterOptions* options);
extern void melody_filter_options_cmd3(CFilterOptions* options);
extern void melody_filter_options_cmd4(CFilterOptions* options);
extern void melody_filter_options_cmd5(CFilterOptions* options);
extern void melody_filter_options_start_in_answer(CFilterOptions* options);
extern void melody_filter_options_handle_rag(CFilterOptions* options);
extern void melody_filter_options_handle_search_query(CFilterOptions* options);
extern void melody_filter_options_handle_multi_hop(CFilterOptions* options);
extern void melody_filter_options_stream_non_grounded_answer(CFilterOptions* options);
extern void melody_filter_options_stream_tool_actions(CFilterOptions* options);
extern void melody_filter_options_stream_processed_params(CFilterOptions* options);
extern void melody_filter_options_cofl_decode_xml_text(CFilterOptions* options, bool enabled);
extern void melody_filter_options_cofl_nested_xml(CFilterOptions* options, bool enabled);
extern void melody_filter_options_with_left_trimmed(CFilterOptions* options);
extern void melody_filter_options_with_right_trimmed(CFilterOptions* options);
extern void melody_filter_options_with_chunk_size(CFilterOptions* options, size_t size);
extern void melody_filter_options_with_inclusive_stops_with_len(CFilterOptions* options, const MelodyStr* stops, size_t stops_len);
extern void melody_filter_options_with_exclusive_stops_with_len(CFilterOptions* options, const MelodyStr* stops, size_t stops_len);
extern void melody_filter_options_remove_token_with_len(CFilterOptions* options, MelodyStr token);

// Filter functions
extern CFilter* melody_filter_new(const CFilterOptions* options);
extern void melody_filter_free(CFilter* filter);
// Returns NULL if filter is NULL or decoded_token is absent.
extern CAggregatedResultResponse* melody_filter_write_decoded_with_len(CFilter* filter, MelodyStr decoded_token);
extern CAggregatedResultResponse* melody_filter_flush_partials_with_len(CFilter* filter);
extern void melody_aggregated_result_free_with_len(CAggregatedResultResponse* res);
