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
//! - `CAggregatedResultResponse` returned by `write_decoded` and `flush_partials`: **Caller owns**, must call `melody_aggregated_result_free`
//! - `CVisionGenerationResponse` returned by `melody_parse_vision_generation`: **Caller owns**, must call `melody_vision_generation_free`
//! - Pointers passed as arguments: **Caller retains ownership**, must remain valid for call duration
//!
//! # String representations
//!
//! Every function and struct that carries user-controlled text exists in two
//! forms. The original ones use NUL-terminated `char*` strings and are
//! deprecated: a NUL inside the text silently truncates it. The `_with_len` /
//! `WithLen` ones use length-delimited [`MelodyStr`] strings, which may contain
//! NUL, and must be released with the matching `_with_len` free function.
//!
//! The Rust structs are generic over the string type ([`InputStr`] for
//! caller-owned inputs, [`OutputStr`] for melody-owned outputs), so both forms
//! share one implementation. Error messages stay `char*` in both forms.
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
use std::collections::BTreeMap;
use std::ffi::{CStr, CString, NulError};
use std::os::raw::c_char;
use std::panic::{self, AssertUnwindSafe};
use std::ptr;
use std::slice;
use std::str::Utf8Error;

// ============================================================================
// String representations
// ============================================================================

/// A string in a caller-owned argument or option struct.
///
/// The `char*` implementation reproduces the deprecated functions' existing
/// behaviour exactly; only the [`MelodyStr`] implementation is null-safe and
/// strict about errors throughout.
pub trait InputStr: Copy {
    /// Returns the bytes, or `None` if the string is absent (null).
    ///
    /// # Safety
    ///
    /// A `char*` must be null or point to a NUL-terminated string; a
    /// [`MelodyStr`] must satisfy [`MelodyStr::as_bytes`]. Either must stay
    /// valid for `'a`.
    unsafe fn bytes<'a>(self) -> Option<&'a [u8]>;

    /// Reads a field that callers always set, replacing invalid UTF-8 with
    /// U+FFFD.
    ///
    /// # Safety
    ///
    /// A `char*` must be non-null and NUL-terminated; a [`MelodyStr`] must
    /// satisfy [`MelodyStr::as_bytes`] (absent reads as `""`).
    unsafe fn required_lossy(self) -> String;

    /// Reads a template string.
    ///
    /// # Safety
    ///
    /// Same as [`InputStr::required_lossy`]. A `char*` that is not valid
    /// UTF-8 panics.
    ///
    /// # Errors
    ///
    /// A [`MelodyStr`] that is not valid UTF-8 returns an error naming
    /// `field`.
    unsafe fn template<'a>(self, field: &str) -> Result<&'a str, String>;
}

impl InputStr for *const c_char {
    unsafe fn bytes<'a>(self) -> Option<&'a [u8]> {
        if self.is_null() {
            None
        } else {
            Some(unsafe { CStr::from_ptr(self) }.to_bytes())
        }
    }

    unsafe fn required_lossy(self) -> String {
        unsafe { CStr::from_ptr(self) }
            .to_string_lossy()
            .into_owned()
    }

    unsafe fn template<'a>(self, _field: &str) -> Result<&'a str, String> {
        Ok(unsafe { CStr::from_ptr(self) }.to_str().unwrap())
    }
}

impl InputStr for MelodyStr {
    unsafe fn bytes<'a>(self) -> Option<&'a [u8]> {
        unsafe { self.as_bytes() }
    }

    unsafe fn required_lossy(self) -> String {
        unsafe { lossy(self) }.unwrap_or_default()
    }

    unsafe fn template<'a>(self, field: &str) -> Result<&'a str, String> {
        match unsafe { self.to_str_strict() } {
            None => Ok(""),
            Some(Ok(t)) => Ok(t),
            Some(Err(_)) => Err(format!("{field} is not valid UTF-8")),
        }
    }
}

/// A string melody allocates for a result struct.
pub trait OutputStr: Copy {
    /// The absent (null) value.
    const ABSENT: Self;

    /// Allocates `s`. Fails if this representation cannot hold it (a `char*`
    /// cannot hold NUL).
    ///
    /// # Errors
    ///
    /// Returns the [`NulError`] for a `char*` containing NUL.
    fn try_new(s: String) -> Result<Self, NulError>;

    /// Releases a string created by [`OutputStr::try_new`]. Does nothing if
    /// the string is absent.
    ///
    /// # Safety
    ///
    /// `self` must be absent or come from [`OutputStr::try_new`], and must not
    /// be used afterwards.
    unsafe fn free(self);

    /// Allocates the `char*` error message that accompanies this result type.
    /// A deprecated `char*` result replaces a message containing NUL with
    /// `fallback`; a [`MelodyStr`] result escapes the NULs instead.
    fn error_message(msg: &str, fallback: &str) -> *mut c_char;
}

impl OutputStr for *mut c_char {
    const ABSENT: Self = ptr::null_mut();

    fn try_new(s: String) -> Result<Self, NulError> {
        CString::new(s).map(CString::into_raw)
    }

    unsafe fn free(self) {
        if !self.is_null() {
            drop(unsafe { CString::from_raw(self) });
        }
    }

    fn error_message(msg: &str, fallback: &str) -> *mut c_char {
        CString::new(msg)
            .unwrap_or_else(|_| CString::new(fallback).unwrap())
            .into_raw()
    }
}

impl OutputStr for MelodyStr {
    const ABSENT: Self = MelodyStr::ABSENT;

    fn try_new(s: String) -> Result<Self, NulError> {
        Ok(MelodyStr::from_string(s))
    }

    unsafe fn free(self) {
        unsafe { MelodyStr::free(self) };
    }

    fn error_message(msg: &str, _fallback: &str) -> *mut c_char {
        CString::new(msg.replace('\0', "\\0"))
            .expect("NUL bytes were escaped")
            .into_raw()
    }
}

/// Reads an input as text, replacing invalid UTF-8 with U+FFFD.
unsafe fn lossy<S: InputStr>(s: S) -> Option<String> {
    unsafe { s.bytes() }.map(|b| String::from_utf8_lossy(b).into_owned())
}

/// Reads an input as UTF-8 text.
unsafe fn strict<'a, S: InputStr>(s: S) -> Option<Result<&'a str, Utf8Error>> {
    unsafe { s.bytes() }.map(std::str::from_utf8)
}

/// Allocates an output string. A `char*` output containing NUL panics; the
/// panic is caught at the FFI boundary and returned as an error.
fn out_str<S: OutputStr>(s: String) -> S {
    S::try_new(s).unwrap()
}

fn out_opt_str<S: OutputStr>(s: Option<String>) -> S {
    s.map_or(S::ABSENT, out_str)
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
    /// The string type of the result.
    type Str: OutputStr;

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
            let error =
                T::Str::error_message(&msg, "Rust panic: error message contained null bytes");
            Box::into_raw(Box::new(T::from_error(error)))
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
pub struct CAggregatedResultT<S> {
    /// Content text (null if none)
    pub content: S,
    /// Reasoning text (null if none)
    pub reasoning: S,
    /// Array of tool calls
    pub tool_calls: *mut CAccumulatedToolCallT<S>,
    /// Number of tool calls
    pub tool_calls_len: usize,
    /// Array of citations
    pub citations: *mut CFilterCitationT<S>,
    /// Number of citations
    pub citations_len: usize,
    /// Array of search query deltas
    pub search_queries: *mut CSearchQueryDeltaT<S>,
    /// Number of search queries
    pub search_queries_len: usize,
}

/// [`CAggregatedResultT`] with `char*` strings (deprecated).
pub type CAggregatedResult = CAggregatedResultT<*mut c_char>;
/// [`CAggregatedResultT`] with [`MelodyStr`] strings.
pub type CAggregatedResultWithLen = CAggregatedResultT<MelodyStr>;

/// C-compatible representation of `AccumulatedToolCall`
#[repr(C)]
pub struct CAccumulatedToolCallT<S> {
    /// Index of this tool call
    pub index: usize,
    /// Tool call ID
    pub id: S,
    /// Tool name
    pub name: S,
    /// Tool call arguments (JSON string)
    pub arguments: S,
    /// Array of processed parameters
    pub processed_params: *mut CFilterToolParameterT<S>,
    /// Number of processed parameters
    pub processed_params_len: usize,
}

/// [`CAccumulatedToolCallT`] with `char*` strings (deprecated).
pub type CAccumulatedToolCall = CAccumulatedToolCallT<*mut c_char>;
/// [`CAccumulatedToolCallT`] with [`MelodyStr`] strings.
pub type CAccumulatedToolCallWithLen = CAccumulatedToolCallT<MelodyStr>;

/// C-compatible representation of `SearchQueryDelta`
#[repr(C)]
pub struct CSearchQueryDeltaT<S> {
    /// Index of this search query
    pub index: usize,
    /// Search query text
    pub text: S,
}

/// [`CSearchQueryDeltaT`] with `char*` strings (deprecated).
pub type CSearchQueryDelta = CSearchQueryDeltaT<*mut c_char>;
/// [`CSearchQueryDeltaT`] with [`MelodyStr`] strings.
pub type CSearchQueryDeltaWithLen = CSearchQueryDeltaT<MelodyStr>;

/// C-compatible representation of `FilterCitation`.
///
/// Used both in filter results (melody-owned) and in message citations
/// passed to the render functions (caller-owned).
#[repr(C)]
pub struct CFilterCitationT<S> {
    /// Character index where the citation starts
    pub start_index: usize,
    /// Character index where the citation ends (exclusive)
    pub end_index: usize,
    /// The cited text
    pub text: S,
    /// Array of sources for this citation
    pub sources: *mut CSource,
    /// Number of sources
    pub sources_len: usize,
    /// Whether this citation appears in a thinking block
    pub is_thinking: bool,
}

/// [`CFilterCitationT`] with `char*` strings (deprecated).
pub type CFilterCitation = CFilterCitationT<*mut c_char>;
/// [`CFilterCitationT`] with [`MelodyStr`] strings.
pub type CFilterCitationWithLen = CFilterCitationT<MelodyStr>;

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
pub struct CAggregatedResultResponseT<S> {
    /// Pointer to the aggregated result (null if error)
    pub result: *mut CAggregatedResultT<S>,
    /// Null-terminated C string containing the error (null if success)
    pub error: *mut c_char,
}

/// [`CAggregatedResultResponseT`] with `char*` strings (deprecated).
pub type CAggregatedResultResponse = CAggregatedResultResponseT<*mut c_char>;
/// [`CAggregatedResultResponseT`] with [`MelodyStr`] strings.
pub type CAggregatedResultResponseWithLen = CAggregatedResultResponseT<MelodyStr>;

impl<S: OutputStr> ErrorResponse for CAggregatedResultResponseT<S> {
    type Str = S;

    fn from_error(error: *mut c_char) -> Self {
        Self {
            result: ptr::null_mut(),
            error,
        }
    }
}

/// Type discriminant for [`CVisionSegmentT`].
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
pub struct CVisionElementT<S> {
    /// `type:` field (never null; may be empty).
    pub element_type: S,
    /// Bounding box (null if absent).
    pub bbox: *mut CVisionBBox,
    /// Description (null if absent).
    pub description: S,
    /// Title (null if absent).
    pub title: S,
    /// HTML markup (null if absent).
    pub html: S,
    /// `true` when recovered from a truncated generation (see
    /// `melody_parse_truncated_vision_generation`).
    pub truncated: bool,
}

/// [`CVisionElementT`] with `char*` strings (deprecated).
pub type CVisionElement = CVisionElementT<*mut c_char>;
/// [`CVisionElementT`] with [`MelodyStr`] strings.
pub type CVisionElementWithLen = CVisionElementT<MelodyStr>;

/// One segment of a vision generation.
#[repr(C)]
pub struct CVisionSegmentT<S> {
    /// Segment type (`text` or `element`).
    pub type_: CVisionSegmentType,
    /// Text content when `type_ == Text` (null otherwise).
    pub text: S,
    /// Element content when `type_ == Element` (null otherwise).
    pub element: *mut CVisionElementT<S>,
}

/// [`CVisionSegmentT`] with `char*` strings (deprecated).
pub type CVisionSegment = CVisionSegmentT<*mut c_char>;
/// [`CVisionSegmentT`] with [`MelodyStr`] strings.
pub type CVisionSegmentWithLen = CVisionSegmentT<MelodyStr>;

/// Parsed vision generation.
#[repr(C)]
pub struct CVisionGenerationT<S> {
    /// Ordered segments.
    pub segments: *mut CVisionSegmentT<S>,
    /// Number of segments.
    pub segments_len: usize,
}

/// [`CVisionGenerationT`] with `char*` strings (deprecated).
pub type CVisionGeneration = CVisionGenerationT<*mut c_char>;
/// [`CVisionGenerationT`] with [`MelodyStr`] strings.
pub type CVisionGenerationWithLen = CVisionGenerationT<MelodyStr>;

/// Result-or-error wrapper for [`CVisionGenerationT`].
#[repr(C)]
pub struct CVisionGenerationResponseT<S> {
    /// Parsed result (null if error).
    pub result: *mut CVisionGenerationT<S>,
    /// Error message (null if success).
    pub error: *mut c_char,
}

/// [`CVisionGenerationResponseT`] with `char*` strings (deprecated).
pub type CVisionGenerationResponse = CVisionGenerationResponseT<*mut c_char>;
/// [`CVisionGenerationResponseT`] with [`MelodyStr`] strings.
pub type CVisionGenerationResponseWithLen = CVisionGenerationResponseT<MelodyStr>;

impl<S: OutputStr> ErrorResponse for CVisionGenerationResponseT<S> {
    type Str = S;

    fn from_error(error: *mut c_char) -> Self {
        Self {
            result: ptr::null_mut(),
            error,
        }
    }
}

/// Struct for returning either a render prompt result or an error (mutually exclusive, one is always null)
#[repr(C)]
pub struct CRenderResultT<S> {
    /// The rendered prompt (null if error)
    pub result: S,
    /// Null-terminated C string containing the error (null if success)
    pub error: *mut c_char,
}

/// [`CRenderResultT`] with a `char*` result (deprecated).
pub type CRenderResult = CRenderResultT<*mut c_char>;
/// [`CRenderResultT`] with a [`MelodyStr`] result.
pub type CRenderResultWithLen = CRenderResultT<MelodyStr>;

impl<S: OutputStr> ErrorResponse for CRenderResultT<S> {
    type Str = S;

    fn from_error(error: *mut c_char) -> Self {
        Self {
            result: S::ABSENT,
            error,
        }
    }
}

/// C-compatible representation of `FilterToolParameter`
#[repr(C)]
pub struct CFilterToolParameterT<S> {
    /// Parameter name
    pub name: S,
    /// Value delta
    pub value_delta: S,
}

/// [`CFilterToolParameterT`] with `char*` strings (deprecated).
pub type CFilterToolParameter = CFilterToolParameterT<*mut c_char>;
/// [`CFilterToolParameterT`] with [`MelodyStr`] strings.
pub type CFilterToolParameterWithLen = CFilterToolParameterT<MelodyStr>;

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
unsafe fn read_stops<S: InputStr>(stops: *const S, stops_len: usize) -> Vec<String> {
    unsafe { c_slice(stops, stops_len) }
        .iter()
        .map(|&s| unsafe { s.required_lossy() })
        .collect()
}

/// Adds inclusive stops
///
/// Deprecated: a NUL truncates each stop. Use
/// `melody_filter_options_with_inclusive_stops_with_len`.
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
/// `stops` must be valid null-terminated C strings
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_with_inclusive_stops(
    options: *mut CFilterOptions,
    stops: *const *const c_char,
    stops_len: usize,
) {
    if !options.is_null() && !stops.is_null() {
        let stops = unsafe { read_stops(stops, stops_len) };
        unsafe { update_options(options, |o| o.with_inclusive_stops(stops)) };
    }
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

/// Adds exclusive stops
///
/// Deprecated: a NUL truncates each stop. Use
/// `melody_filter_options_with_exclusive_stops_with_len`.
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
/// `stops` must be valid null-terminated C strings
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_with_exclusive_stops(
    options: *mut CFilterOptions,
    stops: *const *const c_char,
    stops_len: usize,
) {
    if !options.is_null() && !stops.is_null() {
        let stops = unsafe { read_stops(stops, stops_len) };
        unsafe { update_options(options, |o| o.with_exclusive_stops(stops)) };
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

/// Removes a token from the special token map
///
/// Deprecated: a NUL truncates the token. Use
/// `melody_filter_options_remove_token_with_len`.
///
/// # Safety
/// `options` must be a valid pointer returned from `melody_filter_options_new`
/// `token` must be a valid null-terminated C string
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_options_remove_token(
    options: *mut CFilterOptions,
    token: *const c_char,
) {
    if options.is_null() {
        return;
    }
    if let Some(token) = unsafe { lossy(token) } {
        unsafe { update_options(options, |o| o.remove_token(&token)) };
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

/// Writes a decoded token to the filter
///
/// Deprecated: a NUL truncates the token, and a NUL in the output fails the
/// call. Use `melody_filter_write_decoded_with_len`.
///
/// # Safety
/// - `filter` must be a valid pointer returned from `melody_filter_new`
/// - `decoded_token` must be a valid null-terminated C string
/// - The returned `CAggregatedResultResponse` must be freed with `melody_aggregated_result_free`
///
/// # Returns
/// Returns null if inputs are invalid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_write_decoded(
    filter: *mut CFilter,
    decoded_token: *const c_char,
) -> *mut CAggregatedResultResponse {
    unsafe { write_decoded(filter, decoded_token) }
}

/// Writes a decoded token, given as a length-delimited string, to the filter
///
/// # Safety
/// - `filter` must be a valid pointer returned from `melody_filter_new`
/// - `decoded_token` must be a valid `MelodyStr`
/// - The returned `CAggregatedResultResponseWithLen` must be freed with
///   `melody_aggregated_result_free_with_len`
///
/// # Returns
/// Returns null if `filter` is null or `decoded_token` is absent.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_write_decoded_with_len(
    filter: *mut CFilter,
    decoded_token: MelodyStr,
) -> *mut CAggregatedResultResponseWithLen {
    unsafe { write_decoded(filter, decoded_token) }
}

unsafe fn write_decoded<I: InputStr, O: OutputStr>(
    filter: *mut CFilter,
    decoded_token: I,
) -> *mut CAggregatedResultResponseT<O> {
    if filter.is_null() {
        return ptr::null_mut();
    }
    let Some(token) = (unsafe { decoded_token.bytes() }) else {
        return ptr::null_mut();
    };

    catch_panic(AssertUnwindSafe(|| unsafe {
        let filter = &mut *(filter.cast::<FilterImpl>());
        let token_str = String::from_utf8_lossy(token);

        let result = filter.write_decoded(&token_str);
        Box::into_raw(Box::new(CAggregatedResultResponseT {
            result: convert_aggregated_to_c(result),
            error: ptr::null_mut(),
        }))
    }))
}

/// Flushes any partial outputs from the filter
///
/// Deprecated: a NUL in the output fails the call. Use
/// `melody_filter_flush_partials_with_len`.
///
/// # Safety
/// - `filter` must be a valid pointer returned from `melody_filter_new`
/// - The returned `CAggregatedResultResponse` must be freed with `melody_aggregated_result_free`
///
/// # Returns
/// Returns null if filter is null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_flush_partials(
    filter: *mut CFilter,
) -> *mut CAggregatedResultResponse {
    unsafe { flush_partials(filter) }
}

/// Flushes any partial outputs from the filter, with length-delimited strings
///
/// # Safety
/// - `filter` must be a valid pointer returned from `melody_filter_new`
/// - The returned `CAggregatedResultResponseWithLen` must be freed with
///   `melody_aggregated_result_free_with_len`
///
/// # Returns
/// Returns null if filter is null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_filter_flush_partials_with_len(
    filter: *mut CFilter,
) -> *mut CAggregatedResultResponseWithLen {
    unsafe { flush_partials(filter) }
}

unsafe fn flush_partials<O: OutputStr>(filter: *mut CFilter) -> *mut CAggregatedResultResponseT<O> {
    if filter.is_null() {
        return ptr::null_mut();
    }

    catch_panic(AssertUnwindSafe(|| unsafe {
        let filter = &mut *(filter.cast::<FilterImpl>());
        let result = filter.flush_partials();
        Box::into_raw(Box::new(CAggregatedResultResponseT {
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
unsafe fn convert_aggregated_to_c<S: OutputStr>(
    result: FilterAggregatedResult,
) -> *mut CAggregatedResultT<S> {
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
                        .map(|p| CFilterToolParameterT {
                            name: out_str(p.name),
                            value_delta: out_str(p.value_delta),
                        })
                        .collect(),
                );
                CAccumulatedToolCallT {
                    index: tc.index,
                    id: out_str(tc.id),
                    name: out_str(tc.name),
                    arguments: out_str(tc.arguments),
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
            .map(|sq| CSearchQueryDeltaT {
                index: sq.index,
                text: out_str(sq.text),
            })
            .collect(),
    );

    Box::into_raw(Box::new(CAggregatedResultT {
        content: out_opt_str(result.content),
        reasoning: out_opt_str(result.reasoning),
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
unsafe fn convert_citation_to_c<S: OutputStr>(citation: FilterCitation) -> CFilterCitationT<S> {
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

    CFilterCitationT {
        start_index: citation.start_index,
        end_index: citation.end_index,
        text: out_str(citation.text),
        sources,
        sources_len,
        is_thinking: citation.is_thinking,
    }
}

/// Frees a `CAggregatedResultResponse` struct and all nested allocations
///
/// # Safety
/// `res` must be a valid pointer returned from `melody_filter_write_decoded` or `melody_filter_flush_partials`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_aggregated_result_free(res: *mut CAggregatedResultResponse) {
    unsafe { free_aggregated_result(res) };
}

/// Frees a `CAggregatedResultResponseWithLen` struct and all nested allocations
///
/// # Safety
/// `res` must be a valid pointer returned from
/// `melody_filter_write_decoded_with_len` or `melody_filter_flush_partials_with_len`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_aggregated_result_free_with_len(
    res: *mut CAggregatedResultResponseWithLen,
) {
    unsafe { free_aggregated_result(res) };
}

unsafe fn free_aggregated_result<S: OutputStr>(res: *mut CAggregatedResultResponseT<S>) {
    if res.is_null() {
        return;
    }

    unsafe {
        let res = Box::from_raw(res);
        OutputStr::free(res.error);
        if res.result.is_null() {
            return;
        }
        let r = Box::from_raw(res.result);
        OutputStr::free(r.content);
        OutputStr::free(r.reasoning);
        for tc in take_raw_array(r.tool_calls, r.tool_calls_len) {
            OutputStr::free(tc.id);
            OutputStr::free(tc.name);
            OutputStr::free(tc.arguments);
            for p in take_raw_array(tc.processed_params, tc.processed_params_len) {
                OutputStr::free(p.name);
                OutputStr::free(p.value_delta);
            }
        }
        for citation in take_raw_array(r.citations, r.citations_len) {
            OutputStr::free(citation.text);
            for source in take_raw_array(citation.sources, citation.sources_len) {
                drop(take_raw_array(
                    source.tool_result_indices,
                    source.tool_result_indices_len,
                ));
            }
        }
        for sq in take_raw_array(r.search_queries, r.search_queries_len) {
            OutputStr::free(sq.text);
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
pub struct CToolT<S> {
    /// Tool name
    pub name: S,
    /// Tool description
    pub description: S,
    /// JSON string representing parameters (Map<String, Value>)
    pub parameters_json: *const c_char,
}

/// [`CToolT`] with `char*` strings (deprecated).
pub type CTool = CToolT<*const c_char>;
/// [`CToolT`] with [`MelodyStr`] strings.
pub type CToolWithLen = CToolT<MelodyStr>;

/// C-compatible struct for image placeholders.
#[repr(C)]
pub struct CImageT<S> {
    /// Image template placeholder
    pub template_placeholder: S,
}

/// [`CImageT`] with `char*` strings (deprecated).
pub type CImage = CImageT<*const c_char>;
/// [`CImageT`] with [`MelodyStr`] strings.
pub type CImageWithLen = CImageT<MelodyStr>;

/// C-compatible struct for content.
#[repr(C)]
pub struct CContentT<S> {
    /// Content type enum
    pub content_type: CContentType,
    /// Text content (null if None)
    pub text: S,
    /// Thinking content (null if None)
    pub thinking: S,
    /// Pointer to image struct (null if None)
    pub image: *const CImageT<S>,
    /// Document as a JSON string (null if None)
    pub document_json: *const c_char,
    /// Pointer to array of multipart content structs (null if None)
    pub multipart: *const CContentT<S>,
    /// Number of multipart content items
    pub multipart_len: usize,
}

/// [`CContentT`] with `char*` strings (deprecated).
pub type CContent = CContentT<*const c_char>;
/// [`CContentT`] with [`MelodyStr`] strings.
pub type CContentWithLen = CContentT<MelodyStr>;

/// C-compatible struct for tool calls.
#[repr(C)]
pub struct CToolCallT<S> {
    /// Tool call ID
    pub id: S,
    /// Tool call name
    pub name: S,
    /// Parameters as a JSON string
    pub parameters_json: S,
}

/// [`CToolCallT`] with `char*` strings (deprecated).
pub type CToolCall = CToolCallT<*const c_char>;
/// [`CToolCallT`] with [`MelodyStr`] strings.
pub type CToolCallWithLen = CToolCallT<MelodyStr>;

/// C-compatible struct for messages.
///
/// In C, the citations are `CFilterCitation` / `CFilterCitationWithLen`.
#[repr(C)]
pub struct CMessageT<S> {
    /// Message role enum
    pub role: CRole,
    /// Pointer to array of content structs
    pub content: *const CContentT<S>,
    /// Number of content items
    pub content_len: usize,
    /// Pointer to array of tool calls
    pub tool_calls: *const CToolCallT<S>,
    /// Number of tool calls
    pub tool_calls_len: usize,
    /// Tool call ID (null if None)
    pub tool_call_id: S,
    /// Citations
    pub citations: *const CFilterCitationT<S>,
    /// Number of citations
    pub citations_len: usize,
}

/// [`CMessageT`] with `char*` strings (deprecated).
pub type CMessage = CMessageT<*const c_char>;
/// [`CMessageT`] with [`MelodyStr`] strings.
pub type CMessageWithLen = CMessageT<MelodyStr>;

/// C-compatible struct for CMD3 render options.
#[repr(C)]
pub struct CRenderCmd3OptionsT<S> {
    /// Pointer to array of messages
    pub messages: *const CMessageT<S>,
    /// Number of messages
    pub messages_len: usize,
    /// Optional template ID to use instead of template string
    pub template_id: S,
    /// Template
    pub template: S,
    /// Jinja template
    pub template_jinja: S,
    /// Whether to use the jinja template
    pub use_jinja: bool,
    /// Developer instruction
    pub dev_instruction: S,
    /// Pointer to array of document JSON strings
    pub documents_json: *const *const c_char,
    /// Number of documents
    pub documents_len: usize,
    /// Pointer to array of available tools
    pub available_tools: *const CToolT<S>,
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
    pub response_prefix: S,
    /// JSON schema
    pub json_schema: S,
    /// Whether JSON mode is enabled
    pub json_mode: bool,
    /// Additional template fields as a JSON string
    pub additional_template_fields_json: *const c_char,
    /// Escaped special tokens as a JSON string
    pub escaped_special_tokens_json: *const c_char,
}

/// [`CRenderCmd3OptionsT`] with `char*` strings (deprecated).
pub type CRenderCmd3Options = CRenderCmd3OptionsT<*const c_char>;
/// [`CRenderCmd3OptionsT`] with [`MelodyStr`] strings.
pub type CRenderCmd3OptionsWithLen = CRenderCmd3OptionsT<MelodyStr>;

/// C-compatible struct for CMD4 render options.
#[repr(C)]
pub struct CRenderCmd4OptionsT<S> {
    /// Pointer to array of messages
    pub messages: *const CMessageT<S>,
    /// Number of messages
    pub messages_len: usize,
    /// Optional template ID to use instead of template string
    pub template_id: S,
    /// Template
    pub template: S,
    /// Jinja template
    pub template_jinja: S,
    /// Whether to use the jinja template
    pub use_jinja: bool,
    /// Developer instruction
    pub dev_instruction: S,
    /// Platform instruction
    pub platform_instruction: S,
    /// Pointer to array of document JSON strings
    pub documents_json: *const *const c_char,
    /// Number of documents
    pub documents_len: usize,
    /// Pointer to array of available tools
    pub available_tools: *const CToolT<S>,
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
    pub response_prefix: S,
    /// JSON schema
    pub json_schema: S,
    /// Whether JSON mode is enabled
    pub json_mode: bool,
    /// Additional template fields as a JSON string
    pub additional_template_fields_json: *const c_char,
    /// Escaped special tokens as a JSON string
    pub escaped_special_tokens_json: *const c_char,
}

/// [`CRenderCmd4OptionsT`] with `char*` strings (deprecated).
pub type CRenderCmd4Options = CRenderCmd4OptionsT<*const c_char>;
/// [`CRenderCmd4OptionsT`] with [`MelodyStr`] strings.
pub type CRenderCmd4OptionsWithLen = CRenderCmd4OptionsT<MelodyStr>;

/// C-compatible struct for CMD5 render options.
///
/// CMD5 shares its option schema with CMD4, so `CRenderCmd5Options` is a type
/// alias for `CRenderCmd4Options`. The `melody_render_cmd5` function delegates
/// to the CMD5 jinja template internally.
pub type CRenderCmd5Options = CRenderCmd4Options;
/// CMD5 counterpart of [`CRenderCmd4OptionsWithLen`].
pub type CRenderCmd5OptionsWithLen = CRenderCmd4OptionsWithLen;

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
    unsafe { lossy(ptr) }
        .and_then(|s| serde_json::from_str::<Map<String, Value>>(&s).ok())
        .unwrap_or_default()
}

/// Parses a C string pointer as a JSON value.
unsafe fn parse_json_value(ptr: *const c_char) -> Value {
    unsafe { lossy(ptr) }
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

unsafe fn convert_ctool<S: InputStr>(tool: &CToolT<S>) -> Tool {
    Tool {
        name: unsafe { tool.name.required_lossy() },
        description: unsafe { tool.description.required_lossy() },
        parameters: unsafe { parse_json_object(tool.parameters_json) },
    }
}

unsafe fn convert_cimage<S: InputStr>(image: &CImageT<S>) -> Image {
    Image {
        template_placeholder: unsafe { image.template_placeholder.required_lossy() },
    }
}

unsafe fn convert_ccontent<S: InputStr>(content: &CContentT<S>) -> Content {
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

unsafe fn convert_ctool_call<S: InputStr>(tc: &CToolCallT<S>) -> ToolCall {
    ToolCall {
        id: unsafe { tc.id.required_lossy() },
        name: unsafe { tc.name.required_lossy() },
        parameters: unsafe { tc.parameters_json.required_lossy() },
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

unsafe fn convert_ccitation<S: InputStr>(cit: &CFilterCitationT<S>) -> FilterCitation {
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

unsafe fn convert_cmessage<S: InputStr>(msg: &CMessageT<S>) -> Message {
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

unsafe fn convert_cmessages<S: InputStr>(
    messages: *const CMessageT<S>,
    len: usize,
) -> Vec<Message> {
    unsafe { c_slice(messages, len) }
        .iter()
        .map(|m| unsafe { convert_cmessage(m) })
        .collect()
}

unsafe fn convert_ctools<S: InputStr>(tools: *const CToolT<S>, len: usize) -> Vec<Tool> {
    unsafe { c_slice(tools, len) }
        .iter()
        .map(|t| unsafe { convert_ctool(t) })
        .collect()
}

unsafe fn convert_cmd3_options<'a, S: InputStr>(
    opts: &CRenderCmd3OptionsT<S>,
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

    let template = unsafe { opts.template.template("template") }?;
    let template_jinja = unsafe { opts.template_jinja.template("template_jinja") }?;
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

unsafe fn convert_cmd4_options<'a, S: InputStr>(
    opts: &CRenderCmd4OptionsT<S>,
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
    let template = unsafe { opts.template.template("template") }?;
    let template_jinja = unsafe { opts.template_jinja.template("template_jinja") }?;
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

/// Wraps a render outcome in a result struct. A legacy `char*` result that
/// would contain NUL is replaced by a fixed message, as it always has been.
fn render_result<S: OutputStr>(rendered: Result<String, String>) -> *mut CRenderResultT<S> {
    let response = match rendered {
        Ok(s) => CRenderResultT {
            result: S::try_new(s)
                .unwrap_or_else(|_| out_str("result contained null bytes".to_owned())),
            error: ptr::null_mut(),
        },
        Err(e) => {
            CRenderResultT::from_error(S::error_message(&e, "error message contained null bytes"))
        }
    };
    Box::into_raw(Box::new(response))
}

unsafe fn render_cmd3_from_c<S: InputStr>(
    opts: *const CRenderCmd3OptionsT<S>,
) -> Result<String, String> {
    let opts = unsafe { opts.as_ref() }.ok_or_else(|| "null options pointer".to_owned())?;
    let rust_opts = unsafe { convert_cmd3_options(opts) }?;
    render_cmd3(&rust_opts).map_err(|e| e.to_string())
}

unsafe fn render_cmd4_from_c<S: InputStr>(
    opts: *const CRenderCmd4OptionsT<S>,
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

/// Renders CMD3 template and returns a struct with result or error.
///
/// Deprecated: a NUL truncates the input strings, and a rendered prompt
/// containing NUL is replaced by an error message. Use
/// `melody_render_cmd3_with_len`.
///
/// # Safety
/// Caller must free return value with `melody_render_result_free`.
///
/// # Returns
/// Returns a result struct with either the rendered output or an error message.
/// If a panic occurs, returns a result struct with an error describing the panic.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_render_cmd3(opts: *const CRenderCmd3Options) -> *mut CRenderResult {
    catch_panic(AssertUnwindSafe(|| {
        render_result(unsafe { render_cmd3_from_c(opts) })
    }))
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
    opts: *const CRenderCmd3OptionsWithLen,
) -> *mut CRenderResultWithLen {
    catch_panic(AssertUnwindSafe(|| {
        render_result(unsafe { render_cmd3_from_c(opts) })
    }))
}

/// Renders CMD4 template and returns a struct with result or error.
///
/// Deprecated: a NUL truncates the input strings, and a rendered prompt
/// containing NUL is replaced by an error message. Use
/// `melody_render_cmd4_with_len`.
///
/// # Safety
/// Caller must free return value with `melody_render_result_free`.
///
/// # Returns
/// Returns a result struct with either the rendered output or an error message.
/// If a panic occurs, returns a result struct with an error describing the panic.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_render_cmd4(opts: *const CRenderCmd4Options) -> *mut CRenderResult {
    catch_panic(AssertUnwindSafe(|| {
        render_result(unsafe { render_cmd4_from_c(opts, false) })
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
    opts: *const CRenderCmd4OptionsWithLen,
) -> *mut CRenderResultWithLen {
    catch_panic(AssertUnwindSafe(|| {
        render_result(unsafe { render_cmd4_from_c(opts, false) })
    }))
}

/// Renders CMD5 template and returns a struct with result or error.
///
/// CMD5 shares its option layout with CMD4 (`CRenderCmd5Options` is a typedef
/// alias for `CRenderCmd4Options`); only the underlying jinja template differs.
///
/// Deprecated: a NUL truncates the input strings, and a rendered prompt
/// containing NUL is replaced by an error message. Use
/// `melody_render_cmd5_with_len`.
///
/// # Safety
/// Caller must free return value with `melody_render_result_free`.
///
/// # Returns
/// Returns a result struct with either the rendered output or an error message.
/// If a panic occurs, returns a result struct with an error describing the panic.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_render_cmd5(opts: *const CRenderCmd5Options) -> *mut CRenderResult {
    catch_panic(AssertUnwindSafe(|| {
        render_result(unsafe { render_cmd4_from_c(opts, true) })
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
    opts: *const CRenderCmd5OptionsWithLen,
) -> *mut CRenderResultWithLen {
    catch_panic(AssertUnwindSafe(|| {
        render_result(unsafe { render_cmd4_from_c(opts, true) })
    }))
}

/// Parse a full vision generation into structured segments.
///
/// Unary only — feed the complete model output, not streaming chunks.
///
/// Deprecated: a NUL truncates the text, and output strings containing NUL
/// come back empty. Use `melody_parse_vision_generation_with_len`.
///
/// # Safety
/// Caller must free the return value with `melody_vision_generation_free`.
/// `text` must be a valid null-terminated UTF-8 C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_parse_vision_generation(
    text: *const c_char,
) -> *mut CVisionGenerationResponse {
    unsafe { parse_vision_from_c(text, false) }
}

/// Like `melody_parse_vision_generation`, but takes and returns
/// length-delimited strings.
///
/// # Safety
/// Caller must free the return value with `melody_vision_generation_free_with_len`.
/// `text` must be a valid `MelodyStr` holding UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_parse_vision_generation_with_len(
    text: MelodyStr,
) -> *mut CVisionGenerationResponseWithLen {
    unsafe { parse_vision_from_c(text, false) }
}

/// Like `melody_parse_vision_generation`, but tolerates a generation cut off
/// mid-`[visual_element]` block, recovering the trailing partial element instead of
/// erroring. Only call this when the caller already knows generation stopped due to
/// a token limit — a bad `bbox` on a *closed* element still errors.
///
/// Deprecated: use `melody_parse_truncated_vision_generation_with_len`.
///
/// # Safety
/// Caller must free the return value with `melody_vision_generation_free`.
/// `text` must be a valid null-terminated UTF-8 C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_parse_truncated_vision_generation(
    text: *const c_char,
) -> *mut CVisionGenerationResponse {
    unsafe { parse_vision_from_c(text, true) }
}

/// Like `melody_parse_truncated_vision_generation`, but takes and returns
/// length-delimited strings.
///
/// # Safety
/// Caller must free the return value with `melody_vision_generation_free_with_len`.
/// `text` must be a valid `MelodyStr` holding UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_parse_truncated_vision_generation_with_len(
    text: MelodyStr,
) -> *mut CVisionGenerationResponseWithLen {
    unsafe { parse_vision_from_c(text, true) }
}

unsafe fn parse_vision_from_c<I: InputStr, O: OutputStr>(
    text: I,
    truncated: bool,
) -> *mut CVisionGenerationResponseT<O> {
    catch_panic(AssertUnwindSafe(|| {
        let Some(text) = (unsafe { strict(text) }) else {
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
            Ok(parsed) => Box::into_raw(Box::new(CVisionGenerationResponseT {
                result: unsafe { convert_vision_generation_to_c(parsed) },
                error: ptr::null_mut(),
            })),
            Err(e) => vision_generation_error(&e.to_string()),
        }
    }))
}

fn vision_generation_error<S: OutputStr>(msg: &str) -> *mut CVisionGenerationResponseT<S> {
    Box::into_raw(Box::new(CVisionGenerationResponseT::from_error(
        S::error_message(msg, "error message contained null bytes"),
    )))
}

/// Allocates a vision output string. A legacy `char*` that would contain NUL
/// becomes empty, as it always has.
fn vision_str<S: OutputStr>(s: String) -> S {
    S::try_new(s).unwrap_or_else(|_| out_str(String::new()))
}

fn vision_opt_str<S: OutputStr>(s: Option<String>) -> S {
    s.map_or(S::ABSENT, vision_str)
}

/// Converts a [`VisionGeneration`] to its C representation.
///
/// # Safety
/// The returned pointer must be freed with the matching vision free function.
unsafe fn convert_vision_generation_to_c<S: OutputStr>(
    parsed: VisionGeneration,
) -> *mut CVisionGenerationT<S> {
    let segments_len = parsed.segments.len();
    let segments = into_raw_array(
        parsed
            .segments
            .into_iter()
            .map(|seg| unsafe { convert_vision_segment_to_c(seg) })
            .collect(),
    );
    Box::into_raw(Box::new(CVisionGenerationT {
        segments,
        segments_len,
    }))
}

unsafe fn convert_vision_segment_to_c<S: OutputStr>(segment: VisionSegment) -> CVisionSegmentT<S> {
    match segment {
        VisionSegment::Text { text } => CVisionSegmentT {
            type_: CVisionSegmentType::Text,
            text: vision_str(text),
            element: ptr::null_mut(),
        },
        VisionSegment::Element { element } => CVisionSegmentT {
            type_: CVisionSegmentType::Element,
            text: S::ABSENT,
            element: Box::into_raw(Box::new(unsafe { convert_vision_element_to_c(element) })),
        },
    }
}

unsafe fn convert_vision_element_to_c<S: OutputStr>(element: VisionElement) -> CVisionElementT<S> {
    let bbox = element.bbox.map_or(ptr::null_mut(), |b| {
        Box::into_raw(Box::new(CVisionBBox {
            top_left_x: b.top_left_x,
            top_left_y: b.top_left_y,
            bottom_right_x: b.bottom_right_x,
            bottom_right_y: b.bottom_right_y,
        }))
    });

    CVisionElementT {
        element_type: vision_str(element.element_type),
        bbox,
        description: vision_opt_str(element.description),
        title: vision_opt_str(element.title),
        html: vision_opt_str(element.html),
        truncated: element.truncated,
    }
}

/// Frees a `CVisionGenerationResponse` and all nested allocations.
///
/// # Safety
/// `res` must be a valid pointer returned from `melody_parse_vision_generation`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_vision_generation_free(res: *mut CVisionGenerationResponse) {
    unsafe { free_vision_generation_response(res) };
}

/// Frees a `CVisionGenerationResponseWithLen` and all nested allocations.
///
/// # Safety
/// `res` must be a valid pointer returned from
/// `melody_parse_vision_generation_with_len` or
/// `melody_parse_truncated_vision_generation_with_len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_vision_generation_free_with_len(
    res: *mut CVisionGenerationResponseWithLen,
) {
    unsafe { free_vision_generation_response(res) };
}

unsafe fn free_vision_generation_response<S: OutputStr>(res: *mut CVisionGenerationResponseT<S>) {
    if res.is_null() {
        return;
    }
    unsafe {
        let res = Box::from_raw(res);
        OutputStr::free(res.error);
        if res.result.is_null() {
            return;
        }
        let parsed = Box::from_raw(res.result);
        for seg in take_raw_array(parsed.segments, parsed.segments_len) {
            OutputStr::free(seg.text);
            if !seg.element.is_null() {
                let el = Box::from_raw(seg.element);
                OutputStr::free(el.element_type);
                if !el.bbox.is_null() {
                    drop(Box::from_raw(el.bbox));
                }
                OutputStr::free(el.description);
                OutputStr::free(el.title);
                OutputStr::free(el.html);
            }
        }
    }
}

/// Frees a `CRenderResult` struct and its strings.
///
/// # Safety
/// `res` must be a valid pointer returned from a melody render function.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_render_result_free(res: *mut CRenderResult) {
    unsafe { free_render_result(res) };
}

/// Frees a `CRenderResultWithLen` struct and its strings.
///
/// # Safety
/// `res` must be a valid pointer returned from a melody `_with_len` render
/// function.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn melody_render_result_free_with_len(res: *mut CRenderResultWithLen) {
    unsafe { free_render_result(res) };
}

unsafe fn free_render_result<S: OutputStr>(res: *mut CRenderResultT<S>) {
    if res.is_null() {
        return;
    }
    unsafe {
        let res = Box::from_raw(res);
        OutputStr::free(res.result);
        OutputStr::free(res.error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_cmd4_c_options(
        template: &str,
        template_jinja: &str,
        use_jinja: bool,
    ) -> (CRenderCmd4Options, CString, CString) {
        let (opts, c_template, c_template_jinja, _c_template_id) =
            empty_cmd4_c_options_with_template_id(template, template_jinja, use_jinja, None);
        (opts, c_template, c_template_jinja)
    }

    fn empty_cmd4_c_options_with_template_id(
        template: &str,
        template_jinja: &str,
        use_jinja: bool,
        template_id: Option<&str>,
    ) -> (CRenderCmd4Options, CString, CString, Option<CString>) {
        let c_template = CString::new(template).unwrap();
        let c_template_jinja = CString::new(template_jinja).unwrap();
        let c_template_id = template_id.map(|id| CString::new(id).unwrap());
        let opts = CRenderCmd4Options {
            messages: ptr::null(),
            messages_len: 0,
            template_id: c_template_id.as_ref().map_or(ptr::null(), |s| s.as_ptr()),
            template: c_template.as_ptr(),
            template_jinja: c_template_jinja.as_ptr(),
            use_jinja,
            dev_instruction: ptr::null(),
            platform_instruction: ptr::null(),
            documents_json: ptr::null(),
            documents_len: 0,
            available_tools: ptr::null(),
            available_tools_len: 0,
            grounding: CGrounding::Disabled,
            has_grounding: false,
            reasoning_type: CReasoningType::Enabled,
            has_reasoning_type: false,
            response_prefix: ptr::null(),
            json_schema: ptr::null(),
            json_mode: false,
            additional_template_fields_json: ptr::null(),
            escaped_special_tokens_json: ptr::null(),
        };
        (opts, c_template, c_template_jinja, c_template_id)
    }

    fn input(s: &str) -> MelodyStr {
        MelodyStr {
            ptr: s.as_ptr(),
            len: s.len(),
        }
    }

    fn cmd4_with_len_options(
        messages: &[CMessageWithLen],
        template_id: &str,
    ) -> CRenderCmd4OptionsWithLen {
        CRenderCmd4OptionsWithLen {
            messages: messages.as_ptr(),
            messages_len: messages.len(),
            template_id: input(template_id),
            template: MelodyStr::ABSENT,
            template_jinja: MelodyStr::ABSENT,
            use_jinja: false,
            dev_instruction: MelodyStr::ABSENT,
            platform_instruction: MelodyStr::ABSENT,
            documents_json: ptr::null(),
            documents_len: 0,
            available_tools: ptr::null(),
            available_tools_len: 0,
            grounding: CGrounding::Disabled,
            has_grounding: false,
            reasoning_type: CReasoningType::Disabled,
            has_reasoning_type: false,
            response_prefix: MelodyStr::ABSENT,
            json_schema: MelodyStr::ABSENT,
            json_mode: false,
            additional_template_fields_json: ptr::null(),
            escaped_special_tokens_json: ptr::null(),
        }
    }

    fn text_content(text: &str) -> CContentWithLen {
        CContentWithLen {
            content_type: CContentType::Text,
            text: input(text),
            thinking: MelodyStr::ABSENT,
            image: ptr::null(),
            document_json: ptr::null(),
            multipart: ptr::null(),
            multipart_len: 0,
        }
    }

    fn user_message(content: &[CContentWithLen]) -> CMessageWithLen {
        CMessageWithLen {
            role: CRole::User,
            content: content.as_ptr(),
            content_len: content.len(),
            tool_calls: ptr::null(),
            tool_calls_len: 0,
            tool_call_id: MelodyStr::ABSENT,
            citations: ptr::null(),
            citations_len: 0,
        }
    }

    #[test]
    fn test_convert_cmd4_options_preserves_template_jinja_without_use_jinja() {
        let custom = "CUSTOM_CMD5_TEMPLATE_OUTPUT";
        let (opts, _t, _tj) = empty_cmd4_c_options("", custom, false);
        let rust_opts = unsafe { convert_cmd4_options(&opts) }.unwrap();
        assert_eq!(rust_opts.template_jinja, custom);
    }

    #[test]
    fn test_render_cmd5_rejects_liquid_template_after_ffi_conversion() {
        let (opts, _t, _tj) = empty_cmd4_c_options("{% liquid %}", "", false);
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
        let (opts, _t, _tj) = empty_cmd4_c_options("", custom, false);
        let rust_opts = unsafe { convert_cmd4_options(&opts) }.unwrap();
        let rendered = render_cmd5(&rust_opts).unwrap();
        assert_eq!(rendered, custom);
    }

    #[test]
    fn test_render_cmd5_template_id_ignores_leftover_liquid_template_after_ffi_conversion() {
        let (opts, _t, _tj, _tid) =
            empty_cmd4_c_options_with_template_id("{% liquid %}", "", false, Some("cmd5"));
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

            melody_aggregated_result_free(result_ptr);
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

            melody_aggregated_result_free(result_ptr);
        }
    }

    #[test]
    fn test_panic_message_with_nul_is_escaped_with_len() {
        let result_ptr = catch_panic::<CRenderResultWithLen>(|| panic!("bad\0input"));
        unsafe {
            let error_str = CStr::from_ptr((*result_ptr).error).to_str().unwrap();
            assert_eq!(error_str, "Rust panic: bad\\0input");
            melody_render_result_free_with_len(result_ptr);
        }
    }

    #[test]
    fn test_panic_message_with_nul_keeps_legacy_fallback() {
        let result_ptr = catch_panic::<CRenderResult>(|| panic!("bad\0input"));
        unsafe {
            let error_str = CStr::from_ptr((*result_ptr).error).to_str().unwrap();
            assert_eq!(error_str, "Rust panic: error message contained null bytes");
            melody_render_result_free(result_ptr);
        }
    }

    #[test]
    fn test_render_cmd4_with_len_preserves_nul_in_message() {
        let content = [text_content("before\0after")];
        let messages = [user_message(&content)];
        let opts = cmd4_with_len_options(&messages, "cmd4");
        unsafe {
            let res = melody_render_cmd4_with_len(&opts);
            assert!((*res).error.is_null());
            let rendered = (*res).result.to_str_strict().unwrap().unwrap();
            assert!(rendered.contains("before\0after"), "{rendered:?}");
            melody_render_result_free_with_len(res);
        }
    }

    #[test]
    fn test_render_with_len_invalid_template_utf8_is_an_error() {
        let bytes = [0xff_u8];
        let mut opts = cmd4_with_len_options(&[], "");
        opts.template_id = MelodyStr::ABSENT;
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
    fn test_filter_with_len_preserves_nul_in_content() {
        unsafe {
            let filter = melody_filter_new(ptr::null());
            let mut content = Vec::new();
            for token in ["hello\0", "\0world"] {
                let res = melody_filter_write_decoded_with_len(filter, input(token));
                assert!((*res).error.is_null());
                if let Some(bytes) = (*(*res).result).content.as_bytes() {
                    content.extend_from_slice(bytes);
                }
                melody_aggregated_result_free_with_len(res);
            }
            let res = melody_filter_flush_partials_with_len(filter);
            if let Some(bytes) = (*(*res).result).content.as_bytes() {
                content.extend_from_slice(bytes);
            }
            melody_aggregated_result_free_with_len(res);
            melody_filter_free(filter);
            assert_eq!(content, b"hello\0\0world");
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
    fn test_vision_with_len_preserves_nul_in_text() {
        unsafe {
            let res = melody_parse_vision_generation_with_len(input("a\0b"));
            assert!((*res).error.is_null());
            let generation = &*(*res).result;
            let segments = c_slice(generation.segments, generation.segments_len);
            let text: Vec<u8> = segments
                .iter()
                .filter_map(|s| s.text.as_bytes())
                .flatten()
                .copied()
                .collect();
            assert_eq!(text, b"a\0b");
            melody_vision_generation_free_with_len(res);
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
