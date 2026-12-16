// Package cstr prepares Go strings for the Rust FFI, which reads C strings
// only up to the first NUL byte.
package cstr

import "strings"

// NULReplacement is U+2400 SYMBOL FOR NULL. The tokenizer decode in
// src/tokenizers.rs uses the same character for NULs in decoded text.
const NULReplacement = "\u2400"

// ReplaceNUL replaces NUL bytes with NULReplacement so they are not truncated
// at the C string boundary.
func ReplaceNUL(s string) string {
	return strings.ReplaceAll(s, "\x00", NULReplacement)
}
