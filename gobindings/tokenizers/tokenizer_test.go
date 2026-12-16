package tokenizers

import (
	"testing"

	"github.com/stretchr/testify/require"
)

func TestFromFile(t *testing.T) {
	tk, err := FromFile("../data/bert-base-uncased.json")
	require.NoError(t, err)
	defer tk.Close()
	require.Equal(t, uint32(30522), tk.VocabSize())
}

func TestEncode_ReplacesNUL(t *testing.T) {
	tk, err := FromFile("../data/multilingual+255k+bos+eos+sptok+fim+agents3.json")
	require.NoError(t, err)
	defer tk.Close()

	enc := tk.EncodeWithOptions("a\x00b c", false, WithReturnOffsets())
	// Offsets are byte offsets, so a one-byte replacement keeps them aligned
	// with the caller's string.
	require.Equal(t, []Offset{{0, 1}, {1, 2}, {2, 3}, {3, 5}}, enc.Offsets)
	require.Equal(t, "a\x1ab c", tk.Decode(enc.IDs, false))
}

// Token 196 is the byte-level token for 0x00.
func TestDecode_ReplacesNUL(t *testing.T) {
	tk, err := FromFile("../data/multilingual+255k+bos+eos+sptok+fim+agents3.json")
	require.NoError(t, err)
	defer tk.Close()

	foo, _ := tk.Encode("foo", false)
	bar, _ := tk.Encode("bar", false)
	ids := append(append(append([]uint32{}, foo...), 196), bar...)
	require.Equal(t, "foo\x1abar", tk.Decode(ids, false))
}

func TestFromFile_Missing(t *testing.T) {
	tk, err := FromFile("../data/does-not-exist.json")
	require.Error(t, err)
	require.Nil(t, tk)
}
