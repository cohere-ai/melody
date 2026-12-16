//! C Foreign Function Interface (FFI) bindings
//!
//! This module provides C-compatible bindings for the Melody parsing library,
//! primarily intended for use from Go but compatible with any language that can
//! call C functions.
//!
//! # Memory Management
//!
//! **Critical**: All pointers returned by this API must be freed using the
//! corresponding `_free` functions. Failure to do so will result in memory leaks.
//!
//! # Ownership Rules
//!
//! - Pointers returned by `_new` functions: **Caller owns**, must call `_free`
//! - `CAggregatedResultResponse` returned by `melody_filter_write_decoded_with_len` and `melody_filter_flush_partials_with_len`: **Caller owns**, must call `melody_aggregated_result_free_with_len`
//! - `CVisionGenerationResponse` returned by `melody_parse_vision_generation_with_len`: **Caller owns**, must call `melody_vision_generation_free_with_len`
//! - Pointers passed as arguments: **Caller retains ownership**, must remain valid for call duration
//!
//! # Strings
//!
//! Text is passed as length-delimited [`MelodyStr`] strings, which may contain
//! NUL. Error messages, and JSON fields (which escape NUL), stay `char*`.
//!
//! The functions that carry text end in `_with_len`. They replace `char*`
//! functions that had the same name without the suffix, so bindings built for
//! the other version of the library fail to link instead of misreading memory.
//!
//! # Thread Safety
//!
//! Filter instances are NOT thread-safe. Each filter must be used by only one
//! thread at a time, or protected by external synchronization.
//!

use crate::ffi_str::MelodyStr;
use crate::parsing::FilterAggregatedResult;
use crate::parsing::types::{FilterCitation, Source};
use crate::parsing::{
    Filter, FilterImpl, FilterOptions, VisionElement, VisionGeneration, VisionSegment, new_filter,
    parse_truncated_vision_generation, parse_vision_generation,
};
use crate::templating::{
    CitationQuality, Content, ContentType, Document, Grounding, Image, Message, ReasoningType,
    Role, SafetyMode, Tool, ToolCall,
};
use crate::templating::{
    RenderCmd3Options, RenderCmd4Options, render_cmd3, render_cmd4, render_cmd5,
};
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::panic::{self, AssertUnwindSafe};
use std::ptr;
use std::slice;

// ============================================================================
// String helpers
// ============================================================================

/// Reads an input as text, replacing invalid UTF-8 with U+FFFD.
unsafe fn lossy(s: MelodyStr) -> Option<String> {
    unsafe { s.to_str_lossy() }.map(Cow::into_owned)
}

/// Reads a field that callers always set; absent reads as `""`.
unsafe fn required_lossy(s: MelodyStr) -> String {
    unsafe { lossy(s) }.unwrap_or_default()
}

/// Reads a template string; absent reads as `""`.
///
/// # Errors
///
/// Returns an error naming `field` if the template is not valid UTF-8.
unsafe fn read_template<'a>(s: MelodyStr, field: &str) -> Result<&'a str, String> {
    match unsafe { s.to_str_strict() } {
        None => Ok(""),
        Some(Ok(t)) => Ok(t),
        Some(Err(_)) => Err(format!("{field} is not valid UTF-8")),
    }
}

/// Reads a NUL-terminated JSON string, replacing invalid UTF-8 with U+FFFD.
/// JSON escapes NUL, so these fields stay `char*`.
unsafe fn lossy_c(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        None
    } else {
        Some(
            unsafe { CStr::from_ptr(ptr) }
                .to_string_lossy()
                .into_owned(),
        )
    }
}

/// Allocates an error message, escaping any NUL so it fits a `char*`.
fn error_message(msg: &str) -> *mut c_char {
    CString::new(msg.replace('\0', "\\0"))
        .expect("NUL bytes were escaped")
        .into_raw()
}

/// Releases a string created by [`error_message`]. Does nothing if null.
unsafe fn free_c_string(s: *mut c_char) {
    if !s.is_null() {
        drop(unsafe { CString::from_raw(s) });
    }
}

/// Returns an array of `len` elements as a slice; null or empty gives `&[]`.
unsafe fn c_slice<'a, T>(array: *const T, len: usize) -> &'a [T] {
    if array.is_null() || len == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(array, len) }
    }
}

/// Moves `values` to the heap as a C array; an empty vector gives null.
fn into_raw_array<T>(values: Vec<T>) -> *mut T {
    if values.is_empty() {
        ptr::null_mut()
    } else {
        Box::into_raw(values.into_boxed_slice()).cast::<T>()
    }
}

/// Takes back an array created by [`into_raw_array`].
unsafe fn take_raw_array<T>(array: *mut T, len: usize) -> Vec<T> {
    if array.is_null() || len == 0 {
        Vec::new()
    } else {
        unsafe { Box::from_raw(ptr::slice_from_raw_parts_mut(array, len)) }.into_vec()
    }
}

// ============================================================================
// Panic Guard Helpers
// ============================================================================
//
// These helpers catch Rust panics at the FFI boundary to prevent them from
// unwinding into the Go runtime, which would cause undefined behavior.
//
// IMPORTANT: Panics that cross FFI boundaries cause undefined behavior.
// All extern "C" functions must catch panics and convert them to error returns.

/// A result-or-error response struct.
trait ErrorResponse {
    fn from_error(error: *mut c_char) -> Self;
}

/// Catches panics and returns a response with an error if one occurs.
fn catch_panic<T: ErrorResponse>(f: impl FnOnce() -> *mut T + panic::UnwindSafe) -> *mut T {
    match panic::catch_unwind(f) {
        Ok(result) => result,
        Err(e) => {
            let msg = if let Some(s) = e.downcast_ref::<&str>() {
                format!("Rust panic: {s}")
            } else if let Some(s) = e.downcast_ref::<String>() {
                format!("Rust panic: {s}")
            } else {
                "Rust panic: unknown error".to_string()
            };
            Box::into_raw(Box::new(T::from_error(error_message(&msg))))
        }
    }
}

/// Opaque pointer to a Filter instance
#[repr(C)]
pub struct CFilter {
    /// Internal marker for opaque pointer
    _private: [u8; 0],
}

/// Opaque pointer to `FilterOptions`
#[repr(C)]
pub struct CFilterOptions {
    /// Internal marker for opaque pointer
    _private: [u8; 0],
}

/// C-compatible representation of `AggregatedResult`
#[repr(C)]
pub struct CAggregatedResult {
    /// Content text (null if none)
    pub content: MelodyStr,
    /// Reasoning text (null if none)
    pub reasoning: MelodyStr,
    /// Array of tool calls
    pub tool_calls: *mut CAccumulatedToolCall,
    /// Number of tool calls
    pub tool_calls_len: usize,
    /// Array of citations
    pub citations: *mut CFilterCitation,
    /// Number of citations
    pub citations_len: usize,
    /// Array of search query deltas
    pub search_queries: *mut CSearchQueryDelta,
    /// Number of search queries
    pub search_queries_len: usize,
}

/// C-compatible representation of `AccumulatedToolCall`
#[repr(C)]
pub struct CAccumulatedToolCall {
    /// Index of this tool call
    pub index: usize,
    /// Tool call ID
    pub id: MelodyStr,
    /// Tool name
    pub name: MelodyStr,
    /// Tool call arguments (JSON string)
    pub arguments: MelodyStr,
    /// Array of processed parameters
    pub processed_params: *mut CFilterToolParameter,
    /// Number of processed parameters
    pub processed_params_len: usize,
}

/// C-compatible representation of `SearchQueryDelta`
#[repr(C)]
pub struct CSearchQueryDelta {
    /// Index of this search query
    pub index: usize,
    /// Search query text
    pub text: MelodyStr,
}

/// C-compatible representation of `FilterCitation`.
///
/// Used both in filter results (melody-owned) and in message citations
/// passed to the render functions (caller-owned).
#[repr(C)]
pub struct CFilterCitation {
    /// Character index where the citation starts
    pub start_index: usize,
    /// Character index where the citation ends (exclusive)
    pub end_index: usize,
    /// The cited text
    pub text: MelodyStr,
    /// Array of sources for this citation
    pub sources: *mut CSource,
    /// Number of sources
    pub sources_len: usize,
    /// Whether this citation appears in a thinking block
    pub is_thinking: bool,
}

/// C-compatible representation of Source
#[repr(C)]
pub struct CSource {
    /// Index of the tool call that produced these results
    pub tool_call_index: usize,
    /// Array of tool result indices
    pub tool_result_indices: *mut usize,
    /// Number of tool result indices
    pub tool_result_indices_len: usize,
}

/// Struct for returning either a `CAggregatedResult` or an error (mutually exclusive, one is always null)
#[repr(C)]
pub struct CAggregatedResultResponse {
    /// Pointer to the aggregated result (null if error)
    pub result: *mut CAggregatedResult,
    /// Null-terminated C string containing the error (null if success)
    pub error: *mut c_char,
}

impl ErrorResponse for CAggregatedResultResponse {
    fn from_error(error: *mut c_char) -> Self {
        Self {
            result: ptr::null_mut(),
            error,
        }
    }
}

/// Type discriminant for [`CVisionSegment`].
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum CVisionSegmentType {
    /// Markdown / plain text segment.
    Text = 0,
    /// Structured `[visual_element]` segment.
    Element = 1,
}

/// Pixel bounding box.
#[repr(C)]
pub struct CVisionBBox {
    /// Left edge (inclusive).
    pub top_left_x: i32,
    /// Top edge (inclusive).
    pub top_left_y: i32,
    /// Right edge (inclusive).
    pub bottom_right_x: i32,
    /// Bottom edge (inclusive).
    pub bottom_right_y: i32,
}

/// Structured content of a `[visual_element]` block.
#[repr(C)]
pub struct CVisionElement {
    /// `type:` field (never null; may be empty).
    pub element_type: MelodyStr,
    /// Bounding box (null if absent).
    pub bbox: *mut CVisionBBox,
    /// Description (null if absent).
    pub description: MelodyStr,
    /// Title (null if absent).
    pub title: MelodyStr,
    /// HTML markup (null if absent).
    pub html: MelodyStr,
    /// `true` when recovered from a truncated generation (see
    /// `melody_parse_truncated_vision_generation_with_len`).
    pub truncated: bool,
}

/// One segment of a vision generation.
#[repr(C)]
pub struct CVisionSegment {
    /// Segment type (`text` or `element`).
    pub type_: CVisionSegmentType,
    /// Text content when `type_ == Text` (null otherwise).
    pub text: MelodyStr,
    /// Element content when `type_ == Element` (null otherwise).
    pub element: *mut CVisionElement,
}

/// Parsed vision generation.
#[repr(C)]
pub struct CVisionGeneration {
    /// Ordered segments.
    pub segments: *mut CVisionSegment,
    /// Number of segments.
    pub segments_len: usize,
}

/// Result-or-error wrapper for [`CVisionGeneration`].
#[repr(C)]
pub struct CVisionGenerationResponse {
    /// Parsed result (null if error).
    pub result: *mut CVisionGeneration,
    /// Error message (null if success).
    pub error: *mut c_char,
}

impl ErrorResponse for CVisionGenerationResponse {
    fn from_error(error: *mut c_char) -> Self {
        Self {
            result: ptr::null_mut(),
            error,
        }
    }
}

/// Struct for returning either a render prompt result or an error (mutually exclusive, one is always null)
#[repr(C)]
pub struct CRenderResult {
    /// The rendered prompt (null if error)
    pub result: MelodyStr,
    /// Null-terminated C string containing the error (null if success)
    pub error: *mut c_char,
}

impl ErrorResponse for CRenderResult {
    fn from_error(error: *mut c_char) -> Self {
        Self {
            result: MelodyStr::ABSENT,
            error,
        }
    }
}

/// C-compatible representation of `FilterToolParameter`
#[repr(C)]
pub struct CFilterToolParameter {
    /// Parameter name
    pub name: MelodyStr,
    /// Value delta
    pub value_delta: MelodyStr,
}

// ============================================================================
// FilterOptions FFI functions
// ============================================================================

/// Creates a new `FilterOptions` instance
///
/// # Safety
/// The returned pointer must be freed with `melody_filter_options_free`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_new() -> *mut CFilterOptions {
    let options = Box::new(FilterOptions::new());
    Box::into_raw(options).cast::<CFilterOptions>()
}

/// Frees a `FilterOptions` instance
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_free(options: *mut CFilterOptions) {
    if !options.is_null() {
        unsafe {
            let _ = Box::from_raw(options.cast::<FilterOptions>());
        }
    }
}

/// Configures options for multi-hop CMD3 format
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_cmd3(options: *mut CFilterOptions) {
    if !options.is_null() {
        unsafe {
            let opts = &mut *(options.cast::<FilterOptions>());
            *opts = std::mem::take(opts).cmd3();
        }
    }
}

/// Configures options for multi-hop CMD4 format
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_cmd4(options: *mut CFilterOptions) {
    if !options.is_null() {
        unsafe {
            let opts = &mut *(options.cast::<FilterOptions>());
            *opts = std::mem::take(opts).cmd4();
        }
    }
}

/// Configures options for multi-hop CMD5 format
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_cmd5(options: *mut CFilterOptions) {
    if !options.is_null() {
        unsafe {
            let opts = &mut *(options.cast::<FilterOptions>());
            *opts = std::mem::take(opts).cmd5();
        }
    }
}

/// Starts parsing in answer (content) mode instead of the preset's default.
/// Must be called after `melody_filter_options_cmd4` / `_cmd5`, which reset the
/// default mode.
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_start_in_answer(options: *mut CFilterOptions) {
    if !options.is_null() {
        unsafe {
            let opts = &mut *(options.cast::<FilterOptions>());
            *opts = std::mem::take(opts).start_in_answer();
        }
    }
}

/// Configures options for RAG format
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_handle_rag(options: *mut CFilterOptions) {
    if !options.is_null() {
        unsafe {
            let opts = &mut *(options.cast::<FilterOptions>());
            *opts = std::mem::take(opts).handle_rag();
        }
    }
}

/// Configures options for search query format
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_handle_search_query(options: *mut CFilterOptions) {
    if !options.is_null() {
        unsafe {
            let opts = &mut *(options.cast::<FilterOptions>());
            *opts = std::mem::take(opts).handle_search_query();
        }
    }
}

/// Configures options for multi-hop format
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_handle_multi_hop(options: *mut CFilterOptions) {
    if !options.is_null() {
        unsafe {
            let opts = &mut *(options.cast::<FilterOptions>());
            *opts = std::mem::take(opts).handle_multi_hop();
        }
    }
}

/// Enables streaming of non-grounded answers
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_stream_non_grounded_answer(
    options: *mut CFilterOptions,
) {
    if !options.is_null() {
        unsafe {
            let opts = &mut *(options.cast::<FilterOptions>());
            *opts = std::mem::take(opts).stream_non_grounded_answer();
        }
    }
}

/// Enables streaming of tool actions
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_stream_tool_actions(options: *mut CFilterOptions) {
    if !options.is_null() {
        unsafe {
            let opts = &mut *(options.cast::<FilterOptions>());
            *opts = std::mem::take(opts).stream_tool_actions();
        }
    }
}

/// Enables streaming of processed parameters
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_stream_processed_params(
    options: *mut CFilterOptions,
) {
    if !options.is_null() {
        unsafe {
            let opts = &mut *(options.cast::<FilterOptions>());
            *opts = std::mem::take(opts).stream_processed_params();
        }
    }
}

/// Enable or disable XML entity decoding for cofl parameter bodies.
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_cofl_decode_xml_text(
    options: *mut CFilterOptions,
    enabled: bool,
) {
    if !options.is_null() {
        unsafe {
            let opts = &mut *(options.cast::<FilterOptions>());
            *opts = std::mem::take(opts).cofl_decode_xml_text(enabled);
        }
    }
}

/// Enable or disable nested `<cofl:value>` cofl parameter parsing.
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_cofl_nested_xml(
    options: *mut CFilterOptions,
    enabled: bool,
) {
    if !options.is_null() {
        unsafe {
            let opts = &mut *(options.cast::<FilterOptions>());
            *opts = std::mem::take(opts).cofl_nested_xml(enabled);
        }
    }
}

/// Sets left trimming
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_with_left_trimmed(options: *mut CFilterOptions) {
    if !options.is_null() {
        unsafe {
            let opts = &mut *(options.cast::<FilterOptions>());
            *opts = std::mem::take(opts).with_left_trimmed();
        }
    }
}

/// Sets right trimming
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_with_right_trimmed(options: *mut CFilterOptions) {
    if !options.is_null() {
        unsafe {
            let opts = &mut *(options.cast::<FilterOptions>());
            *opts = std::mem::take(opts).with_right_trimmed();
        }
    }
}

/// Sets chunk size
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_with_chunk_size(
    options: *mut CFilterOptions,
    size: usize,
) {
    if !options.is_null() {
        unsafe {
            let opts = &mut *(options.cast::<FilterOptions>());
            *opts = std::mem::take(opts).with_chunk_size(size);
        }
    }
}

/// Applies `f` to the options behind `options`, if it is non-null.
unsafe fn update_options(
    options: *mut CFilterOptions,
    f: impl FnOnce(FilterOptions) -> FilterOptions,
) {
    if let Some(opts) = unsafe { options.cast::<FilterOptions>().as_mut() } {
        *opts = f(std::mem::take(opts));
    }
}

/// Reads an array of stop sequences; absent entries become empty strings.
unsafe fn read_stops(stops: *const MelodyStr, stops_len: usize) -> Vec<String> {
    unsafe { c_slice(stops, stops_len) }
        .iter()
        .map(|&s| unsafe { required_lossy(s) })
        .collect()
}

/// Adds inclusive stops given as length-delimited strings.
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
/// `stops` must point to `stops_len` valid `MelodyStr`s
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_with_inclusive_stops_with_len(
    options: *mut CFilterOptions,
    stops: *const MelodyStr,
    stops_len: usize,
) {
    if !options.is_null() && !stops.is_null() {
        let stops = unsafe { read_stops(stops, stops_len) };
        unsafe { update_options(options, |o| o.with_inclusive_stops(stops)) };
    }
}

/// Adds exclusive stops given as length-delimited strings.
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
/// `stops` must point to `stops_len` valid `MelodyStr`s
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_with_exclusive_stops_with_len(
    options: *mut CFilterOptions,
    stops: *const MelodyStr,
    stops_len: usize,
) {
    if !options.is_null() && !stops.is_null() {
        let stops = unsafe { read_stops(stops, stops_len) };
        unsafe { update_options(options, |o| o.with_exclusive_stops(stops)) };
    }
}

/// Removes a token, given as a length-delimited string, from the special
/// token map
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
/// `token` must be a valid `MelodyStr`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_remove_token_with_len(
    options: *mut CFilterOptions,
    token: MelodyStr,
) {
    if options.is_null() {
        return;
    }
    if let Some(token) = unsafe { lossy(token) } {
        unsafe { update_options(options, |o| o.remove_token(&token)) };
    }
}

// ============================================================================
// Filter FFI functions
// ============================================================================

/// Creates a new filter with the given options
///
/// # Safety
/// - `options` can be null for default options, or must be a valid pointer from `melody_filter_options_new`
/// - The returned pointer must be freed with `melody_filter_free`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_new(options: *const CFilterOptions) -> *mut CFilter {
    unsafe {
        let filter = if options.is_null() {
            Box::new(FilterImpl::new())
        } else {
            let opts = &*(options.cast::<FilterOptions>());
            Box::new(new_filter(opts.clone()))
        };
        Box::into_raw(filter).cast::<CFilter>()
    }
}

/// Frees a filter instance
///
/// # Safety
/// `filter` must be a valid pointer returned from `melody_filter_new`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_free(filter: *mut CFilter) {
    if !filter.is_null() {
        unsafe {
            let _ = Box::from_raw(filter.cast::<FilterImpl>());
        }
    }
}

/// Writes a decoded token, given as a length-delimited string, to the filter
///
/// # Safety
/// - `filter` must be a valid pointer returned from `melody_filter_new`
/// - `decoded_token` must be a valid `MelodyStr`
/// - The returned `CAggregatedResultResponse` must be freed with
///   `melody_aggregated_result_free_with_len`
///
/// # Returns
/// Returns null if `filter` is null or `decoded_token` is absent.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_write_decoded_with_len(
    filter: *mut CFilter,
    decoded_token: MelodyStr,
) -> *mut CAggregatedResultResponse {
    if filter.is_null() {
        return ptr::null_mut();
    }
    let Some(token) = (unsafe { decoded_token.as_bytes() }) else {
        return ptr::null_mut();
    };

    catch_panic(AssertUnwindSafe(|| unsafe {
        let filter = &mut *(filter.cast::<FilterImpl>());
        let token_str = String::from_utf8_lossy(token);

        let result = filter.write_decoded(&token_str);
        Box::into_raw(Box::new(CAggregatedResultResponse {
            result: convert_aggregated_to_c(result),
            error: ptr::null_mut(),
        }))
    }))
}

/// Flushes any partial outputs from the filter, with length-delimited strings
///
/// # Safety
/// - `filter` must be a valid pointer returned from `melody_filter_new`
/// - The returned `CAggregatedResultResponse` must be freed with
///   `melody_aggregated_result_free_with_len`
///
/// # Returns
/// Returns null if filter is null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_flush_partials_with_len(
    filter: *mut CFilter,
) -> *mut CAggregatedResultResponse {
    if filter.is_null() {
        return ptr::null_mut();
    }

    catch_panic(AssertUnwindSafe(|| unsafe {
        let filter = &mut *(filter.cast::<FilterImpl>());
        let result = filter.flush_partials();
        Box::into_raw(Box::new(CAggregatedResultResponse {
            result: convert_aggregated_to_c(result),
            error: ptr::null_mut(),
        }))
    }))
}

/// Converts an `AggregatedResult` to its C representation.
///
/// # Safety
/// The returned pointer must be freed with the matching aggregated result
/// free function.
unsafe fn convert_aggregated_to_c(result: FilterAggregatedResult) -> *mut CAggregatedResult {
    let tool_calls_len = result.tool_calls.len();
    let tool_calls = into_raw_array(
        result
            .tool_calls
            .into_iter()
            .map(|tc| {
                let processed_params_len = tc.processed_params.len();
                let processed_params = into_raw_array(
                    tc.processed_params
                        .into_iter()
                        .map(|p| CFilterToolParameter {
                            name: MelodyStr::from_string(p.name),
                            value_delta: MelodyStr::from_string(p.value_delta),
                        })
                        .collect(),
                );
                CAccumulatedToolCall {
                    index: tc.index,
                    id: MelodyStr::from_string(tc.id),
                    name: MelodyStr::from_string(tc.name),
                    arguments: MelodyStr::from_string(tc.arguments),
                    processed_params,
                    processed_params_len,
                }
            })
            .collect(),
    );

    let citations_len = result.citations.len();
    let citations = into_raw_array(
        result
            .citations
            .into_iter()
            .map(|c| unsafe { convert_citation_to_c(c) })
            .collect(),
    );

    let search_queries_len = result.search_queries.len();
    let search_queries = into_raw_array(
        result
            .search_queries
            .into_iter()
            .map(|sq| CSearchQueryDelta {
                index: sq.index,
                text: MelodyStr::from_string(sq.text),
            })
            .collect(),
    );

    Box::into_raw(Box::new(CAggregatedResult {
        content: MelodyStr::from_opt_string(result.content),
        reasoning: MelodyStr::from_opt_string(result.reasoning),
        tool_calls,
        tool_calls_len,
        citations,
        citations_len,
        search_queries,
        search_queries_len,
    }))
}

/// Converts a single `FilterCitation` to its C representation.
///
/// # Safety
/// The returned struct contains heap-allocated pointers that must be freed.
unsafe fn convert_citation_to_c(citation: FilterCitation) -> CFilterCitation {
    let sources_len = citation.sources.len();
    let sources = into_raw_array(
        citation
            .sources
            .into_iter()
            .map(|s| CSource {
                tool_call_index: s.tool_call_index,
                tool_result_indices_len: s.tool_result_indices.len(),
                tool_result_indices: into_raw_array(s.tool_result_indices),
            })
            .collect(),
    );

    CFilterCitation {
        start_index: citation.start_index,
        end_index: citation.end_index,
        text: MelodyStr::from_string(citation.text),
        sources,
        sources_len,
        is_thinking: citation.is_thinking,
    }
}

/// Frees a `CAggregatedResultResponse` struct and all nested allocations
///
/// # Safety
/// `res` must be a valid pointer returned from
/// `melody_filter_write_decoded_with_len` or `melody_filter_flush_partials_with_len`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_aggregated_result_free_with_len(
    res: *mut CAggregatedResultResponse,
) {
    if res.is_null() {
        return;
    }

    unsafe {
        let res = Box::from_raw(res);
        free_c_string(res.error);
        if res.result.is_null() {
            return;
        }
        let r = Box::from_raw(res.result);
        r.content.free();
        r.reasoning.free();
        for tc in take_raw_array(r.tool_calls, r.tool_calls_len) {
            tc.id.free();
            tc.name.free();
            tc.arguments.free();
            for p in take_raw_array(tc.processed_params, tc.processed_params_len) {
                p.name.free();
                p.value_delta.free();
            }
        }
        for citation in take_raw_array(r.citations, r.citations_len) {
            citation.text.free();
            for source in take_raw_array(citation.sources, citation.sources_len) {
                drop(take_raw_array(
                    source.tool_result_indices,
                    source.tool_result_indices_len,
                ));
            }
        }
        for sq in take_raw_array(r.search_queries, r.search_queries_len) {
            sq.text.free();
        }
    }
}

// ============================================================================
// Templating FFI types (C-compatible equivalents)
// ============================================================================

/// C-compatible enum for role types.
///
/// Represents the role of a message in the conversation.
#[repr(C)]
#[derive(Copy, Clone)]
pub enum CRole {
    /// Unknown or unspecified role.
    Unknown = 0,
    /// System message role.
    System = 1,
    /// User message role.
    User = 2,
    /// Chatbot message role.
    Chatbot = 3,
    /// Tool message role.
    Tool = 4,
}

/// C-compatible enum for content types.
///
/// Represents the type of content in a message.
#[repr(C)]
#[derive(Copy, Clone)]
pub enum CContentType {
    /// Unknown or unspecified content type.
    Unknown = 0,
    /// Text content.
    Text = 1,
    /// Thinking/reasoning content.
    Thinking = 2,
    /// Image content.
    Image = 3,
    /// Document content.
    Document = 4,
    /// Multipart content.
    Multipart = 5,
}

/// C-compatible enum for citation quality.
///
/// Indicates the quality or presence of citations.
#[repr(C)]
#[derive(Copy, Clone)]
pub enum CCitationQuality {
    /// Unknown or unspecified citation quality.
    Unknown = 0,
    /// Citations are off.
    Off = 1,
    /// Citations are on.
    On = 2,
}

/// C-compatible enum for grounding options.
///
/// Specifies whether grounding is enabled or disabled.
#[repr(C)]
#[derive(Copy, Clone)]
pub enum CGrounding {
    /// Unknown or unspecified grounding.
    Unknown = 0,
    /// Grounding is enabled.
    Enabled = 1,
    /// Grounding is disabled.
    Disabled = 2,
}

/// C-compatible enum for safety modes.
///
/// Represents the safety mode for rendering.
#[repr(C)]
#[derive(Copy, Clone)]
pub enum CSafetyMode {
    /// Unknown or unspecified safety mode.
    Unknown = 0,
    /// No safety mode.
    None = 1,
    /// Strict safety mode.
    Strict = 2,
    /// Contextual safety mode.
    Contextual = 3,
}

/// C-compatible enum for reasoning types.
///
/// Indicates whether reasoning is enabled or disabled.
#[repr(C)]
#[derive(Copy, Clone)]
pub enum CReasoningType {
    /// Unknown or unspecified reasoning type.
    Unknown = 0,
    /// Reasoning is enabled.
    Enabled = 1,
    /// Reasoning is disabled.
    Disabled = 2,
}

/// C-compatible struct for tool definitions.
#[repr(C)]
pub struct CTool {
    /// Tool name
    pub name: MelodyStr,
    /// Tool description
    pub description: MelodyStr,
    /// JSON string representing parameters (Map<String, Value>)
    pub parameters_json: *const c_char,
}

/// C-compatible struct for image placeholders.
#[repr(C)]
pub struct CImage {
    /// Image template placeholder
    pub template_placeholder: MelodyStr,
}

/// C-compatible struct for content.
#[repr(C)]
pub struct CContent {
    /// Content type enum
    pub content_type: CContentType,
    /// Text content (null if None)
    pub text: MelodyStr,
    /// Thinking content (null if None)
    pub thinking: MelodyStr,
    /// Pointer to image struct (null if None)
    pub image: *const CImage,
    /// Document as a JSON string (null if None)
    pub document_json: *const c_char,
    /// Pointer to array of multipart content structs (null if None)
    pub multipart: *const CContent,
    /// Number of multipart content items
    pub multipart_len: usize,
}

/// C-compatible struct for tool calls.
#[repr(C)]
pub struct CToolCall {
    /// Tool call ID
    pub id: MelodyStr,
    /// Tool call name
    pub name: MelodyStr,
    /// Parameters as a JSON string
    pub parameters_json: MelodyStr,
}

/// C-compatible struct for messages.
///
/// In C, the citations are `CFilterCitation` / `CFilterCitation`.
#[repr(C)]
pub struct CMessage {
    /// Message role enum
    pub role: CRole,
    /// Pointer to array of content structs
    pub content: *const CContent,
    /// Number of content items
    pub content_len: usize,
    /// Pointer to array of tool calls
    pub tool_calls: *const CToolCall,
    /// Number of tool calls
    pub tool_calls_len: usize,
    /// Tool call ID (null if None)
    pub tool_call_id: MelodyStr,
    /// Citations
    pub citations: *const CFilterCitation,
    /// Number of citations
    pub citations_len: usize,
}

/// C-compatible struct for CMD3 render options.
#[repr(C)]
pub struct CRenderCmd3Options {
    /// Pointer to array of messages
    pub messages: *const CMessage,
    /// Number of messages
    pub messages_len: usize,
    /// Optional template ID to use instead of template string
    pub template_id: MelodyStr,
    /// Template
    pub template: MelodyStr,
    /// Jinja template
    pub template_jinja: MelodyStr,
    /// Whether to use the jinja template
    pub use_jinja: bool,
    /// Developer instruction
    pub dev_instruction: MelodyStr,
    /// Pointer to array of document JSON strings
    pub documents_json: *const *const c_char,
    /// Number of documents
    pub documents_len: usize,
    /// Pointer to array of available tools
    pub available_tools: *const CTool,
    /// Number of available tools
    pub available_tools_len: usize,
    /// Safety mode enum
    pub safety_mode: CSafetyMode,
    /// Whether safety mode is set
    pub has_safety_mode: bool,
    /// Citation quality enum
    pub citation_quality: CCitationQuality,
    /// Whether citation quality is set
    pub has_citation_quality: bool,
    /// Reasoning type enum
    pub reasoning_type: CReasoningType,
    /// Whether reasoning type is set
    pub has_reasoning_type: bool,
    /// Whether to skip preamble
    pub skip_preamble: bool,
    /// Response prefix
    pub response_prefix: MelodyStr,
    /// JSON schema
    pub json_schema: MelodyStr,
    /// Whether JSON mode is enabled
    pub json_mode: bool,
    /// Additional template fields as a JSON string
    pub additional_template_fields_json: *const c_char,
    /// Escaped special tokens as a JSON string
    pub escaped_special_tokens_json: *const c_char,
}

/// C-compatible struct for CMD4 render options.
#[repr(C)]
pub struct CRenderCmd4Options {
    /// Pointer to array of messages
    pub messages: *const CMessage,
    /// Number of messages
    pub messages_len: usize,
    /// Optional template ID to use instead of template string
    pub template_id: MelodyStr,
    /// Template
    pub template: MelodyStr,
    /// Jinja template
    pub template_jinja: MelodyStr,
    /// Whether to use the jinja template
    pub use_jinja: bool,
    /// Developer instruction
    pub dev_instruction: MelodyStr,
    /// Platform instruction
    pub platform_instruction: MelodyStr,
    /// Pointer to array of document JSON strings
    pub documents_json: *const *const c_char,
    /// Number of documents
    pub documents_len: usize,
    /// Pointer to array of available tools
    pub available_tools: *const CTool,
    /// Number of available tools
    pub available_tools_len: usize,
    /// Grounding enum
    pub grounding: CGrounding,
    /// Whether grounding is set
    pub has_grounding: bool,
    /// Reasoning type enum
    pub reasoning_type: CReasoningType,
    /// Whether reasoning type is set
    pub has_reasoning_type: bool,
    /// Response prefix
    pub response_prefix: MelodyStr,
    /// JSON schema
    pub json_schema: MelodyStr,
    /// Whether JSON mode is enabled
    pub json_mode: bool,
    /// Additional template fields as a JSON string
    pub additional_template_fields_json: *const c_char,
    /// Escaped special tokens as a JSON string
    pub escaped_special_tokens_json: *const c_char,
}

/// C-compatible struct for CMD5 render options.
///
/// CMD5 shares its option schema with CMD4, so `CRenderCmd5Options` is a type
/// alias for `CRenderCmd4Options`. The `melody_render_cmd5_with_len` function delegates
/// to the CMD5 jinja template internally.
pub type CRenderCmd5Options = CRenderCmd4Options;

// ============================================================================
// Templating FFI conversion helpers
// ============================================================================

/// Maps a `CRole` to a Rust Role.
fn map_role(r: CRole) -> Role {
    match r {
        CRole::Unknown => Role::Unknown,
        CRole::System => Role::System,
        CRole::User => Role::User,
        CRole::Chatbot => Role::Chatbot,
        CRole::Tool => Role::Tool,
    }
}

/// Maps a `CContentType` to a Rust `ContentType`.
fn map_content_type(t: CContentType) -> ContentType {
    match t {
        CContentType::Unknown => ContentType::Unknown,
        CContentType::Text => ContentType::Text,
        CContentType::Thinking => ContentType::Thinking,
        CContentType::Image => ContentType::Image,
        CContentType::Document => ContentType::Document,
        CContentType::Multipart => ContentType::Multipart,
    }
}

/// Maps a `CCitationQuality` to a Rust `CitationQuality`.
fn map_citation_quality(c: CCitationQuality) -> CitationQuality {
    match c {
        CCitationQuality::Unknown => CitationQuality::Unknown,
        CCitationQuality::Off => CitationQuality::Off,
        CCitationQuality::On => CitationQuality::On,
    }
}

/// Maps a `CGrounding` to a Rust Grounding.
fn map_grounding(g: CGrounding) -> Grounding {
    match g {
        CGrounding::Unknown => Grounding::Unknown,
        CGrounding::Enabled => Grounding::Enabled,
        CGrounding::Disabled => Grounding::Disabled,
    }
}

/// Maps a `CSafetyMode` to a Rust `SafetyMode`.
fn map_safety_mode(s: CSafetyMode) -> SafetyMode {
    match s {
        CSafetyMode::Unknown => SafetyMode::Unknown,
        CSafetyMode::None => SafetyMode::None,
        CSafetyMode::Strict => SafetyMode::Strict,
        CSafetyMode::Contextual => SafetyMode::Contextual,
    }
}

/// Maps a `CReasoningType` to a Rust `ReasoningType`.
fn map_reasoning_type(r: CReasoningType) -> ReasoningType {
    match r {
        CReasoningType::Unknown => ReasoningType::Unknown,
        CReasoningType::Enabled => ReasoningType::Enabled,
        CReasoningType::Disabled => ReasoningType::Disabled,
    }
}

/// Parses a C string pointer as a JSON object.
unsafe fn parse_json_object(ptr: *const c_char) -> Map<String, Value> {
    unsafe { lossy_c(ptr) }
        .and_then(|s| serde_json::from_str::<Map<String, Value>>(&s).ok())
        .unwrap_or_default()
}

/// Parses a C string pointer as a JSON value.
unsafe fn parse_json_value(ptr: *const c_char) -> Value {
    unsafe { lossy_c(ptr) }
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or(Value::Null)
}

/// Parses an array of document JSON strings; anything that isn't a JSON
/// object becomes an empty document.
unsafe fn parse_documents(documents_json: *const *const c_char, len: usize) -> Vec<Document> {
    unsafe { c_slice(documents_json, len) }
        .iter()
        .map(|&ptr| match unsafe { parse_json_value(ptr) } {
            Value::Object(m) => m,
            _ => Map::new(),
        })
        .collect()
}

unsafe fn parse_escaped_special_tokens(ptr: *const c_char) -> BTreeMap<String, String> {
    unsafe { parse_json_object(ptr) }
        .into_iter()
        .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string())))
        .collect()
}

unsafe fn convert_ctool(tool: &CTool) -> Tool {
    Tool {
        name: unsafe { required_lossy(tool.name) },
        description: unsafe { required_lossy(tool.description) },
        parameters: unsafe { parse_json_object(tool.parameters_json) },
    }
}

unsafe fn convert_cimage(image: &CImage) -> Image {
    Image {
        template_placeholder: unsafe { required_lossy(image.template_placeholder) },
    }
}

unsafe fn convert_ccontent(content: &CContent) -> Content {
    let image = unsafe { content.image.as_ref() }.map(|i| unsafe { convert_cimage(i) });
    let document = match unsafe { parse_json_value(content.document_json) } {
        Value::Object(m) => Some(m),
        _ => None,
    };
    let multipart = if content.multipart.is_null() {
        None
    } else {
        Some(
            unsafe { c_slice(content.multipart, content.multipart_len) }
                .iter()
                .map(|c| unsafe { convert_ccontent(c) })
                .collect(),
        )
    };
    Content {
        content_type: map_content_type(content.content_type),
        text: unsafe { lossy(content.text) },
        thinking: unsafe { lossy(content.thinking) },
        image,
        document,
        multipart,
    }
}

unsafe fn convert_ctool_call(tc: &CToolCall) -> ToolCall {
    ToolCall {
        id: unsafe { required_lossy(tc.id) },
        name: unsafe { required_lossy(tc.name) },
        parameters: unsafe { required_lossy(tc.parameters_json) },
    }
}

unsafe fn convert_csource(source: &CSource) -> Source {
    Source {
        tool_call_index: source.tool_call_index,
        tool_result_indices: unsafe {
            c_slice(source.tool_result_indices, source.tool_result_indices_len)
        }
        .to_vec(),
        // document_ids resolution isn't wired through the C FFI (the
        // parser can't be configured with a lookup table via C right now).
        // Rust callers should use `FilterOptions::with_message_history`.
        document_ids: Vec::new(),
    }
}

unsafe fn convert_ccitation(cit: &CFilterCitation) -> FilterCitation {
    FilterCitation {
        start_index: cit.start_index,
        end_index: cit.end_index,
        text: unsafe { lossy(cit.text) }.unwrap_or_default(),
        sources: unsafe { c_slice(cit.sources, cit.sources_len) }
            .iter()
            .map(|x| unsafe { convert_csource(x) })
            .collect(),
        is_thinking: cit.is_thinking,
    }
}

unsafe fn convert_cmessage(msg: &CMessage) -> Message {
    Message {
        role: map_role(msg.role),
        content: unsafe { c_slice(msg.content, msg.content_len) }
            .iter()
            .map(|c| unsafe { convert_ccontent(c) })
            .collect(),
        tool_calls: unsafe { c_slice(msg.tool_calls, msg.tool_calls_len) }
            .iter()
            .map(|c| unsafe { convert_ctool_call(c) })
            .collect(),
        tool_call_id: unsafe { lossy(msg.tool_call_id) },
        citations: unsafe { c_slice(msg.citations, msg.citations_len) }
            .iter()
            .map(|c| unsafe { convert_ccitation(c) })
            .collect(),
    }
}

unsafe fn convert_cmessages(messages: *const CMessage, len: usize) -> Vec<Message> {
    unsafe { c_slice(messages, len) }
        .iter()
        .map(|m| unsafe { convert_cmessage(m) })
        .collect()
}

unsafe fn convert_ctools(tools: *const CTool, len: usize) -> Vec<Tool> {
    unsafe { c_slice(tools, len) }
        .iter()
        .map(|t| unsafe { convert_ctool(t) })
        .collect()
}

unsafe fn convert_cmd3_options<'a>(
    opts: &CRenderCmd3Options,
) -> Result<RenderCmd3Options<'a>, String> {
    let mut rs_opts = RenderCmd3Options {
        messages: unsafe { convert_cmessages(opts.messages, opts.messages_len) },
        dev_instruction: unsafe { lossy(opts.dev_instruction) },
        documents: unsafe { parse_documents(opts.documents_json, opts.documents_len) },
        available_tools: unsafe { convert_ctools(opts.available_tools, opts.available_tools_len) },
        safety_mode: if opts.has_safety_mode {
            Some(map_safety_mode(opts.safety_mode))
        } else {
            None
        },
        skip_preamble: opts.skip_preamble,
        response_prefix: unsafe { lossy(opts.response_prefix) },
        json_schema: unsafe { lossy(opts.json_schema) },
        json_mode: opts.json_mode,
        additional_template_fields: unsafe {
            parse_json_object(opts.additional_template_fields_json)
        },
        escaped_special_tokens: unsafe {
            parse_escaped_special_tokens(opts.escaped_special_tokens_json)
        },
        template_id: unsafe { lossy(opts.template_id) },
        use_jinja: opts.use_jinja,
        ..Default::default()
    };

    if opts.has_citation_quality {
        rs_opts.citation_quality = Some(map_citation_quality(opts.citation_quality));
    }

    if opts.has_reasoning_type {
        rs_opts.reasoning_type = Some(map_reasoning_type(opts.reasoning_type));
    }

    let template = unsafe { read_template(opts.template, "template") }?;
    let template_jinja = unsafe { read_template(opts.template_jinja, "template_jinja") }?;
    if !template_jinja.is_empty() && opts.use_jinja {
        return Ok(RenderCmd3Options {
            template_jinja,
            ..rs_opts
        });
    }
    if !template.is_empty() && !opts.use_jinja {
        return Ok(RenderCmd3Options {
            template,
            ..rs_opts
        });
    }
    Ok(rs_opts)
}

unsafe fn convert_cmd4_options<'a>(
    opts: &CRenderCmd4Options,
) -> Result<RenderCmd4Options<'a>, String> {
    let mut rs_opts = RenderCmd4Options {
        messages: unsafe { convert_cmessages(opts.messages, opts.messages_len) },
        dev_instruction: unsafe { lossy(opts.dev_instruction) },
        platform_instruction: unsafe { lossy(opts.platform_instruction) },
        documents: unsafe { parse_documents(opts.documents_json, opts.documents_len) },
        available_tools: unsafe { convert_ctools(opts.available_tools, opts.available_tools_len) },
        response_prefix: unsafe { lossy(opts.response_prefix) },
        json_schema: unsafe { lossy(opts.json_schema) },
        json_mode: opts.json_mode,
        additional_template_fields: unsafe {
            parse_json_object(opts.additional_template_fields_json)
        },
        escaped_special_tokens: unsafe {
            parse_escaped_special_tokens(opts.escaped_special_tokens_json)
        },
        template_id: unsafe { lossy(opts.template_id) },
        use_jinja: opts.use_jinja,
        ..Default::default()
    };
    if opts.has_grounding {
        rs_opts.grounding = Some(map_grounding(opts.grounding));
    }
    if opts.has_reasoning_type {
        rs_opts.reasoning_type = Some(map_reasoning_type(opts.reasoning_type));
    }
    let template = unsafe { read_template(opts.template, "template") }?;
    let template_jinja = unsafe { read_template(opts.template_jinja, "template_jinja") }?;
    if !template_jinja.is_empty() {
        rs_opts.template_jinja = template_jinja;
    }
    if !template.is_empty() && !opts.use_jinja {
        rs_opts.template = template;
    }
    Ok(rs_opts)
}

// ============================================================================
// Templating FFI functions
// ============================================================================

/// Wraps a render outcome in a result struct.
fn render_result(rendered: Result<String, String>) -> *mut CRenderResult {
    let response = match rendered {
        Ok(s) => CRenderResult {
            result: MelodyStr::from_string(s),
            error: ptr::null_mut(),
        },
        Err(e) => CRenderResult::from_error(error_message(&e)),
    };
    Box::into_raw(Box::new(response))
}

unsafe fn render_cmd3_from_c(opts: *const CRenderCmd3Options) -> Result<String, String> {
    let opts = unsafe { opts.as_ref() }.ok_or_else(|| "null options pointer".to_owned())?;
    let rust_opts = unsafe { convert_cmd3_options(opts) }?;
    render_cmd3(&rust_opts).map_err(|e| e.to_string())
}

unsafe fn render_cmd4_from_c(
    opts: *const CRenderCmd4Options,
    cmd5: bool,
) -> Result<String, String> {
    let opts = unsafe { opts.as_ref() }.ok_or_else(|| "null options pointer".to_owned())?;
    let rust_opts = unsafe { convert_cmd4_options(opts) }?;
    let rendered = if cmd5 {
        render_cmd5(&rust_opts)
    } else {
        render_cmd4(&rust_opts)
    };
    rendered.map_err(|e| e.to_string())
}

/// Renders CMD3 template from options with length-delimited strings.
///
/// # Safety
/// Caller must free return value with `melody_render_result_free_with_len`.
///
/// # Returns
/// Returns a result struct with either the rendered output (byte-for-byte,
/// including any NUL) or an error message.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_render_cmd3_with_len(
    opts: *const CRenderCmd3Options,
) -> *mut CRenderResult {
    catch_panic(AssertUnwindSafe(|| {
        render_result(unsafe { render_cmd3_from_c(opts) })
    }))
}

/// Renders CMD4 template from options with length-delimited strings.
///
/// # Safety
/// Caller must free return value with `melody_render_result_free_with_len`.
///
/// # Returns
/// Returns a result struct with either the rendered output (byte-for-byte,
/// including any NUL) or an error message.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_render_cmd4_with_len(
    opts: *const CRenderCmd4Options,
) -> *mut CRenderResult {
    catch_panic(AssertUnwindSafe(|| {
        render_result(unsafe { render_cmd4_from_c(opts, false) })
    }))
}

/// Renders CMD5 template from options with length-delimited strings.
///
/// # Safety
/// Caller must free return value with `melody_render_result_free_with_len`.
///
/// # Returns
/// Returns a result struct with either the rendered output (byte-for-byte,
/// including any NUL) or an error message.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_render_cmd5_with_len(
    opts: *const CRenderCmd5Options,
) -> *mut CRenderResult {
    catch_panic(AssertUnwindSafe(|| {
        render_result(unsafe { render_cmd4_from_c(opts, true) })
    }))
}

/// Parse a full vision generation into structured segments.
///
/// Unary only — feed the complete model output, not streaming chunks.
///
/// # Safety
/// Caller must free the return value with `melody_vision_generation_free_with_len`.
/// `text` must be a valid `MelodyStr` holding UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_parse_vision_generation_with_len(
    text: MelodyStr,
) -> *mut CVisionGenerationResponse {
    unsafe { parse_vision_from_c(text, false) }
}

/// Like `melody_parse_vision_generation_with_len`, but tolerates a generation
/// cut off mid-`[visual_element]` block, recovering the trailing partial element
/// instead of erroring. Only call this when the caller already knows generation
/// stopped due to a token limit — a bad `bbox` on a *closed* element still
/// errors.
///
/// # Safety
/// Caller must free the return value with `melody_vision_generation_free_with_len`.
/// `text` must be a valid `MelodyStr` holding UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_parse_truncated_vision_generation_with_len(
    text: MelodyStr,
) -> *mut CVisionGenerationResponse {
    unsafe { parse_vision_from_c(text, true) }
}

unsafe fn parse_vision_from_c(text: MelodyStr, truncated: bool) -> *mut CVisionGenerationResponse {
    catch_panic(AssertUnwindSafe(|| {
        let Some(text) = (unsafe { text.to_str_strict() }) else {
            return vision_generation_error("null text pointer");
        };
        let Ok(text) = text else {
            return vision_generation_error("text is not valid UTF-8");
        };
        let parsed = if truncated {
            parse_truncated_vision_generation(text)
        } else {
            parse_vision_generation(text)
        };
        match parsed {
            Ok(parsed) => Box::into_raw(Box::new(CVisionGenerationResponse {
                result: unsafe { convert_vision_generation_to_c(parsed) },
                error: ptr::null_mut(),
            })),
            Err(e) => vision_generation_error(&e.to_string()),
        }
    }))
}

fn vision_generation_error(msg: &str) -> *mut CVisionGenerationResponse {
    Box::into_raw(Box::new(CVisionGenerationResponse::from_error(
        error_message(msg),
    )))
}

/// Converts a [`VisionGeneration`] to its C representation.
///
/// # Safety
/// The returned pointer must be freed with the matching vision free function.
unsafe fn convert_vision_generation_to_c(parsed: VisionGeneration) -> *mut CVisionGeneration {
    let segments_len = parsed.segments.len();
    let segments = into_raw_array(
        parsed
            .segments
            .into_iter()
            .map(|seg| unsafe { convert_vision_segment_to_c(seg) })
            .collect(),
    );
    Box::into_raw(Box::new(CVisionGeneration {
        segments,
        segments_len,
    }))
}

unsafe fn convert_vision_segment_to_c(segment: VisionSegment) -> CVisionSegment {
    match segment {
        VisionSegment::Text { text } => CVisionSegment {
            type_: CVisionSegmentType::Text,
            text: MelodyStr::from_string(text),
            element: ptr::null_mut(),
        },
        VisionSegment::Element { element } => CVisionSegment {
            type_: CVisionSegmentType::Element,
            text: MelodyStr::ABSENT,
            element: Box::into_raw(Box::new(unsafe { convert_vision_element_to_c(element) })),
        },
    }
}

unsafe fn convert_vision_element_to_c(element: VisionElement) -> CVisionElement {
    let bbox = element.bbox.map_or(ptr::null_mut(), |b| {
        Box::into_raw(Box::new(CVisionBBox {
            top_left_x: b.top_left_x,
            top_left_y: b.top_left_y,
            bottom_right_x: b.bottom_right_x,
            bottom_right_y: b.bottom_right_y,
        }))
    });

    CVisionElement {
        element_type: MelodyStr::from_string(element.element_type),
        bbox,
        description: MelodyStr::from_opt_string(element.description),
        title: MelodyStr::from_opt_string(element.title),
        html: MelodyStr::from_opt_string(element.html),
        truncated: element.truncated,
    }
}

/// Frees a `CVisionGenerationResponse` and all nested allocations.
///
/// # Safety
/// `res` must be a valid pointer returned from
/// `melody_parse_vision_generation_with_len` or
/// `melody_parse_truncated_vision_generation_with_len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_vision_generation_free_with_len(
    res: *mut CVisionGenerationResponse,
) {
    if res.is_null() {
        return;
    }
    unsafe {
        let res = Box::from_raw(res);
        free_c_string(res.error);
        if res.result.is_null() {
            return;
        }
        let parsed = Box::from_raw(res.result);
        for seg in take_raw_array(parsed.segments, parsed.segments_len) {
            seg.text.free();
            if !seg.element.is_null() {
                let el = Box::from_raw(seg.element);
                el.element_type.free();
                if !el.bbox.is_null() {
                    drop(Box::from_raw(el.bbox));
                }
                el.description.free();
                el.title.free();
                el.html.free();
            }
        }
    }
}

/// Frees a `CRenderResult` struct and its strings.
///
/// # Safety
/// `res` must be a valid pointer returned from a melody `_with_len` render
/// function.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_render_result_free_with_len(res: *mut CRenderResult) {
    if res.is_null() {
        return;
    }
    unsafe {
        let res = Box::from_raw(res);
        res.result.free();
        free_c_string(res.error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(s: &str) -> MelodyStr {
        MelodyStr {
            ptr: s.as_ptr(),
            len: s.len(),
        }
    }

    fn empty_cmd4_c_options(
        template: &str,
        template_jinja: &str,
        use_jinja: bool,
    ) -> CRenderCmd4Options {
        CRenderCmd4Options {
            messages: ptr::null(),
            messages_len: 0,
            template_id: MelodyStr::ABSENT,
            template: input(template),
            template_jinja: input(template_jinja),
            use_jinja,
            dev_instruction: MelodyStr::ABSENT,
            platform_instruction: MelodyStr::ABSENT,
            documents_json: ptr::null(),
            documents_len: 0,
            available_tools: ptr::null(),
            available_tools_len: 0,
            grounding: CGrounding::Disabled,
            has_grounding: false,
            reasoning_type: CReasoningType::Enabled,
            has_reasoning_type: false,
            response_prefix: MelodyStr::ABSENT,
            json_schema: MelodyStr::ABSENT,
            json_mode: false,
            additional_template_fields_json: ptr::null(),
            escaped_special_tokens_json: ptr::null(),
        }
    }

    #[test]
    fn test_convert_cmd4_options_preserves_template_jinja_without_use_jinja() {
        let custom = "CUSTOM_CMD5_TEMPLATE_OUTPUT";
        let opts = empty_cmd4_c_options("", custom, false);
        let rust_opts = unsafe { convert_cmd4_options(&opts) }.unwrap();
        assert_eq!(rust_opts.template_jinja, custom);
    }

    #[test]
    fn test_render_cmd5_rejects_liquid_template_after_ffi_conversion() {
        let opts = empty_cmd4_c_options("{% liquid %}", "", false);
        let rust_opts = unsafe { convert_cmd4_options(&opts) }.unwrap();
        let err = render_cmd5(&rust_opts).unwrap_err();
        assert!(
            err.to_string()
                .contains("does not support liquid templates"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn test_render_cmd5_uses_template_jinja_after_ffi_conversion_without_use_jinja() {
        let custom = "CUSTOM_CMD5_TEMPLATE_OUTPUT";
        let opts = empty_cmd4_c_options("", custom, false);
        let rust_opts = unsafe { convert_cmd4_options(&opts) }.unwrap();
        let rendered = render_cmd5(&rust_opts).unwrap();
        assert_eq!(rendered, custom);
    }

    #[test]
    fn test_render_cmd5_template_id_ignores_leftover_liquid_template_after_ffi_conversion() {
        let mut opts = empty_cmd4_c_options("{% liquid %}", "", false);
        opts.template_id = input("cmd5");
        let rust_opts = unsafe { convert_cmd4_options(&opts) }.unwrap();
        let rendered = render_cmd5(&rust_opts).unwrap();
        assert!(
            rendered.contains("CHATBOT"),
            "template_id=cmd5 should render via jinja, ignoring leftover liquid template"
        );
    }

    #[test]
    fn test_catch_panic_aggregated_result_catches_panic() {
        let result_ptr = catch_panic::<CAggregatedResultResponse>(|| {
            panic!("test panic message");
        });

        assert!(!result_ptr.is_null());

        unsafe {
            let result = &*result_ptr;
            assert!(result.result.is_null());
            assert!(!result.error.is_null());

            let error_str = CStr::from_ptr(result.error).to_str().unwrap();
            assert!(error_str.contains("test panic message"));

            melody_aggregated_result_free_with_len(result_ptr);
        }
    }

    #[test]
    fn test_catch_panic_aggregated_result_success() {
        let result_ptr = catch_panic(|| {
            let c_result = unsafe { convert_aggregated_to_c(FilterAggregatedResult::default()) };
            Box::into_raw(Box::new(CAggregatedResultResponse {
                result: c_result,
                error: ptr::null_mut(),
            }))
        });

        assert!(!result_ptr.is_null());

        unsafe {
            let result = &*result_ptr;
            assert!(!result.result.is_null());
            assert!(result.error.is_null());

            melody_aggregated_result_free_with_len(result_ptr);
        }
    }

    #[test]
    fn test_panic_message_with_nul_is_escaped() {
        let result_ptr = catch_panic::<CRenderResult>(|| panic!("bad\0input"));
        unsafe {
            let error_str = CStr::from_ptr((*result_ptr).error).to_str().unwrap();
            assert_eq!(error_str, "Rust panic: bad\\0input");
            melody_render_result_free_with_len(result_ptr);
        }
    }

    #[test]
    fn test_render_with_len_invalid_template_utf8_is_an_error() {
        let bytes = [0xff_u8];
        let mut opts = empty_cmd4_c_options("", "", false);
        opts.template_jinja = MelodyStr {
            ptr: bytes.as_ptr(),
            len: bytes.len(),
        };
        unsafe {
            let res = melody_render_cmd4_with_len(&opts);
            assert!((*res).result.ptr.is_null());
            let error_str = CStr::from_ptr((*res).error).to_str().unwrap();
            assert!(error_str.contains("template_jinja"), "{error_str}");
            melody_render_result_free_with_len(res);
        }
    }

    #[test]
    fn test_filter_write_decoded_with_len_absent_token_returns_null() {
        unsafe {
            let filter = melody_filter_new(ptr::null());
            assert!(melody_filter_write_decoded_with_len(filter, MelodyStr::ABSENT).is_null());
            melody_filter_free(filter);
        }
    }

    #[test]
    fn test_vision_with_len_rejects_invalid_utf8() {
        let bytes = [b'a', 0xff];
        unsafe {
            let res = melody_parse_vision_generation_with_len(MelodyStr {
                ptr: bytes.as_ptr(),
                len: bytes.len(),
            });
            assert!((*res).result.is_null());
            let error_str = CStr::from_ptr((*res).error).to_str().unwrap();
            assert_eq!(error_str, "text is not valid UTF-8");
            melody_vision_generation_free_with_len(res);
        }
    }
}
