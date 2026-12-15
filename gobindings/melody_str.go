package gobindings

// #include <stdlib.h>
// #include "melody.h"
import "C"
import "unsafe"

// emptyByte gives empty strings a non-nil pointer, so they read as "present
// and empty" rather than "absent".
var emptyByte byte

// toMelodyStr borrows the bytes of s for the duration of a single C call. Only
// pass the result directly as a call argument: C memory must not keep Go
// pointers.
func toMelodyStr(s string) C.MelodyStr {
	if len(s) == 0 {
		return C.MelodyStr{ptr: (*C.uint8_t)(unsafe.Pointer(&emptyByte)), len: 0}
	}
	return C.MelodyStr{ptr: (*C.uint8_t)(unsafe.Pointer(unsafe.StringData(s))), len: C.size_t(len(s))}
}

// MelodyStr copies s into C memory owned by the allocator, for use inside
// C-allocated structs and arrays. An empty string stays "present and empty".
func (a *cAllocator) MelodyStr(s string) C.MelodyStr {
	if len(s) == 0 {
		return C.MelodyStr{ptr: (*C.uint8_t)(a.Malloc(1)), len: 0}
	}
	p := a.Malloc(uintptr(len(s)))
	copy(unsafe.Slice((*byte)(p), len(s)), s)
	return C.MelodyStr{ptr: (*C.uint8_t)(p), len: C.size_t(len(s))}
}

// OptMelodyStr is like MelodyStr, but sends "" as absent. Use it for fields
// where an empty Go string has always meant "not set".
func (a *cAllocator) OptMelodyStr(s string) C.MelodyStr {
	if len(s) == 0 {
		return C.MelodyStr{}
	}
	return a.MelodyStr(s)
}

// fromMelodyStr copies a melody-owned string into Go memory. Absent becomes "".
func fromMelodyStr(s C.MelodyStr) string {
	if s.ptr == nil || s.len == 0 {
		return ""
	}
	return string(unsafe.Slice((*byte)(unsafe.Pointer(s.ptr)), int(s.len)))
}
