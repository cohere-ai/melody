package gobindings

import (
	"errors"
	"fmt"
	"unsafe"
)

// #include <stdlib.h>
// #include "melody.h"
import "C"

// VisionGeneration is the unary parse result for parse-/vision-model generations that
// interleave markdown with [visual_element] blocks.
type VisionGeneration struct {
	Segments []VisionSegment
}

// VisionSegmentType identifies a segment as text or a structured element.
type VisionSegmentType int

const (
	VisionSegmentTypeText VisionSegmentType = iota
	VisionSegmentTypeElement
)

// VisionSegment is either prose or a structured vision element.
type VisionSegment struct {
	Type    VisionSegmentType
	Text    string
	Element *VisionElement
}

// VisionElement is the structured content of a [visual_element] block.
type VisionElement struct {
	Type        string
	BBox        *VisionBBox
	Description *string
	Title       *string
	HTML        *string
	// Truncated is true when this element was recovered from a generation cut off
	// mid-block by ParseTruncatedVisionGeneration.
	Truncated bool
}

// VisionBBox is a pixel bounding box from a bbox: field.
type VisionBBox struct {
	TopLeftX     int
	TopLeftY     int
	BottomRightX int
	BottomRightY int
}

// ParseVisionGeneration parses a complete parse-model generation (unary, not streaming).
func ParseVisionGeneration(text string) (*VisionGeneration, error) {
	return parseVisionGeneration(text, false)
}

// ParseTruncatedVisionGeneration is like ParseVisionGeneration, but tolerates a
// generation that was cut off mid-[visual_element] block: the trailing partial
// element is recovered (with Truncated = true) instead of returning an error, and a
// malformed bbox on that trailing element is dropped rather than erroring.
//
// Only call this when the caller already knows generation stopped due to a token
// limit (e.g. finish_reason == "length") — a malformed bbox on a closed element
// still returns an error, since that reflects a malformed generation rather than
// truncation.
func ParseTruncatedVisionGeneration(text string) (*VisionGeneration, error) {
	return parseVisionGeneration(text, true)
}

func parseVisionGeneration(text string, truncated bool) (*VisionGeneration, error) {
	var res *C.CVisionGenerationResponseWithLen
	if truncated {
		res = C.melody_parse_truncated_vision_generation_with_len(toMelodyStr(text))
	} else {
		res = C.melody_parse_vision_generation_with_len(toMelodyStr(text))
	}
	if res == nil {
		return nil, errors.New("melody_parse_vision_generation returned null result struct")
	}
	defer C.melody_vision_generation_free_with_len(res)

	if res.error != nil {
		return nil, errors.New(C.GoString(res.error))
	}
	if res.result == nil {
		return nil, errors.New("melody_parse_vision_generation returned neither result nor error")
	}

	return convertCVisionGeneration(res.result)
}

func convertCVisionGeneration(cGen *C.CVisionGenerationWithLen) (*VisionGeneration, error) {
	out := &VisionGeneration{}
	if cGen.segments == nil || cGen.segments_len == 0 {
		return out, nil
	}
	cSegs := unsafe.Slice(cGen.segments, int(cGen.segments_len))
	out.Segments = make([]VisionSegment, len(cSegs))
	for i, cs := range cSegs {
		seg, err := convertCVisionSegment(cs)
		if err != nil {
			return nil, err
		}
		out.Segments[i] = seg
	}
	return out, nil
}

func convertCVisionSegment(cs C.CVisionSegmentWithLen) (VisionSegment, error) {
	switch cs.type_ {
	case C.CVisionSegmentType_Text:
		return VisionSegment{
			Type: VisionSegmentTypeText,
			Text: fromMelodyStr(cs.text),
		}, nil
	case C.CVisionSegmentType_Element:
		seg := VisionSegment{Type: VisionSegmentTypeElement}
		if cs.element != nil {
			seg.Element = convertCVisionElement(cs.element)
		}
		return seg, nil
	default:
		return VisionSegment{}, fmt.Errorf("unknown vision segment type: %d", int(cs.type_))
	}
}

func convertCVisionElement(ce *C.CVisionElementWithLen) *VisionElement {
	el := &VisionElement{
		Type: fromMelodyStr(ce.element_type),
	}
	if ce.bbox != nil {
		el.BBox = &VisionBBox{
			TopLeftX:     int(ce.bbox.top_left_x),
			TopLeftY:     int(ce.bbox.top_left_y),
			BottomRightX: int(ce.bbox.bottom_right_x),
			BottomRightY: int(ce.bbox.bottom_right_y),
		}
	}
	if ce.description.ptr != nil {
		s := fromMelodyStr(ce.description)
		el.Description = &s
	}
	if ce.title.ptr != nil {
		s := fromMelodyStr(ce.title)
		el.Title = &s
	}
	if ce.html.ptr != nil {
		s := fromMelodyStr(ce.html)
		el.HTML = &s
	}
	el.Truncated = bool(ce.truncated)
	return el
}
