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

	ids, _ := tk.Encode("foo\x00bar", false)
	require.Equal(t, "foo\u2400bar", tk.Decode(ids, false))
}

// Token 196 is the byte-level token for 0x00.
func TestDecode_ReplacesNUL(t *testing.T) {
	tk, err := FromFile("../data/multilingual+255k+bos+eos+sptok+fim+agents3.json")
	require.NoError(t, err)
	defer tk.Close()

	foo, _ := tk.Encode("foo", false)
	bar, _ := tk.Encode("bar", false)
	ids := append(append(append([]uint32{}, foo...), 196), bar...)
	require.Equal(t, "foo\u2400bar", tk.Decode(ids, false))
}

func TestFromFile_Missing(t *testing.T) {
	tk, err := FromFile("../data/does-not-exist.json")
	require.Error(t, err)
	require.Nil(t, tk)
}
