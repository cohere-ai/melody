package gobindings

import "testing"

func TestMelodyStrRoundTrip(t *testing.T) {
	cases := []string{"", "abc", "\x00abc", "ab\x00c", "abc\x00", "\x00", "\x00\x00"}
	for _, s := range cases {
		if got := fromMelodyStr(toMelodyStr(s)); got != s {
			t.Errorf("borrowed %q: got %q", s, got)
		}

		var a cAllocator
		copied := a.MelodyStr(s)
		if copied.ptr == nil {
			t.Errorf("copied %q: got absent, want present", s)
		}
		if got := fromMelodyStr(copied); got != s {
			t.Errorf("copied %q: got %q", s, got)
		}
		a.FreeAll()
	}
}

func TestOptMelodyStrEmptyIsAbsent(t *testing.T) {
	var a cAllocator
	defer a.FreeAll()
	if s := a.OptMelodyStr(""); s.ptr != nil {
		t.Errorf("got non-nil ptr for empty optional string")
	}
	if s := a.OptMelodyStr("a\x00"); fromMelodyStr(s) != "a\x00" {
		t.Errorf("got %q", fromMelodyStr(s))
	}
}
