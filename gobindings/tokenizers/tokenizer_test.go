package tokenizers

import (
	"os"
	"slices"
	"strings"
	"testing"
)

const multilingualPath = "../data/multilingual+255k+bos+eos+sptok+fim+agents3.json"

func loadMultilingual(t *testing.T) *Tokenizer {
	t.Helper()
	data, err := os.ReadFile(multilingualPath)
	if err != nil {
		t.Fatal(err)
	}
	tk, err := FromBytes(data)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = tk.Close() })
	return tk
}

func TestEncodeDecodePreservesNUL(t *testing.T) {
	tk := loadMultilingual(t)
	for _, s := range []string{"\x00", "\x00abc", "ab\x00c", "abc\x00", "\x00\x00"} {
		ids, tokens := tk.Encode(s, false)
		if len(ids) == 0 || len(tokens) != len(ids) {
			t.Fatalf("%q: ids %v tokens %q", s, ids, tokens)
		}
		if got := tk.Decode(ids, false); got != s {
			t.Errorf("%q: decoded %q", s, got)
		}

		withNUL := tk.EncodeWithOptions(s, true, WithReturnAllAttributes())
		withoutNUL := tk.EncodeWithOptions(strings.ReplaceAll(s, "\x00", ""), true, WithReturnAllAttributes())
		if len(withNUL.IDs) <= len(withoutNUL.IDs) {
			t.Errorf("%q: NUL produced no tokens (%v vs %v)", s, withNUL.IDs, withoutNUL.IDs)
		}
		if got := tk.Decode(withNUL.IDs, true); got != s {
			t.Errorf("%q: decoded with skip_special_tokens %q", s, got)
		}
	}
}

func TestEncodeTokensMayContainNUL(t *testing.T) {
	tk := loadMultilingual(t)
	enc := tk.EncodeWithOptions("ab\x00c", false, WithReturnAllAttributes())
	n := len(enc.IDs)
	if len(enc.Tokens) != n || len(enc.TypeIDs) != n || len(enc.SpecialTokensMask) != n ||
		len(enc.AttentionMask) != n || len(enc.Offsets) != n {
		t.Fatalf("mismatched lengths: %+v", enc)
	}
	last := enc.Offsets[n-1]
	if last[1] != uint(len("ab\x00c")) {
		t.Errorf("last offset %v does not reach end of input", last)
	}
}

func TestEncodeBatchWithLeadingNUL(t *testing.T) {
	tk := loadMultilingual(t)
	plain, _ := tk.Encode("hello", false)
	leading, _ := tk.Encode("\x00hello", false)
	if len(leading) <= len(plain) {
		t.Fatalf("leading NUL dropped text: %v vs %v", leading, plain)
	}
	if !slices.Equal(leading[len(leading)-len(plain):], plain) {
		t.Errorf("text after NUL not encoded: %v vs %v", leading, plain)
	}
}

func TestEncodeEmpty(t *testing.T) {
	tk := loadMultilingual(t)
	if ids, tokens := tk.Encode("", false); ids != nil || tokens != nil {
		t.Errorf("Encode(\"\") = %v, %q", ids, tokens)
	}
	if enc := tk.EncodeWithOptions("", false, WithReturnAllAttributes()); enc.IDs != nil {
		t.Errorf("EncodeWithOptions(\"\") = %+v", enc)
	}
}

func TestConstructionErrors(t *testing.T) {
	if _, err := FromBytes([]byte("not json")); err == nil {
		t.Error("FromBytes: expected error for invalid JSON")
	}
	data, err := os.ReadFile(multilingualPath)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := FromBytesWithTruncation(data, 8, TruncationDirection(7)); err == nil {
		t.Error("FromBytesWithTruncation: expected error for invalid direction")
	}
	if _, err := FromFile("/nonexistent/tokenizer.json"); err == nil {
		t.Error("FromFile: expected error for missing file")
	}
}

func TestFromBytesWithTruncationKeepsTextAfterNUL(t *testing.T) {
	data, err := os.ReadFile(multilingualPath)
	if err != nil {
		t.Fatal(err)
	}
	tk, err := FromBytesWithTruncation(data, 1024, TruncationDirectionRight)
	if err != nil {
		t.Fatal(err)
	}
	defer tk.Close()
	ids, _ := tk.Encode("\x00hello", false)
	if got := tk.Decode(ids, false); got != "\x00hello" {
		t.Errorf("decoded %q", got)
	}
}
