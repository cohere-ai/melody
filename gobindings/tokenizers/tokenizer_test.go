package tokenizers

import (
	"os"
	"strings"
	"testing"

	"github.com/stretchr/testify/require"
)

const multilingualPath = "../data/multilingual+255k+bos+eos+sptok+fim+agents3.json"

func readMultilingual(t *testing.T) []byte {
	t.Helper()
	data, err := os.ReadFile(multilingualPath)
	require.NoError(t, err)
	return data
}

func TestTokenizer_EncodeDecodePreservesNUL(t *testing.T) {
	t.Parallel()

	tk, err := FromBytes(readMultilingual(t))
	require.NoError(t, err)
	defer tk.Close()

	for _, s := range []string{"\x00", "\x00hello", "ab\x00c", "abc\x00", "\x00\x00"} {
		enc := tk.EncodeWithOptions(s, false, WithReturnAllAttributes())
		n := len(enc.IDs)
		require.NotZero(t, n, "%q", s)
		require.Len(t, enc.Tokens, n, "%q", s)
		require.Len(t, enc.TypeIDs, n, "%q", s)
		require.Len(t, enc.SpecialTokensMask, n, "%q", s)
		require.Len(t, enc.AttentionMask, n, "%q", s)
		require.Len(t, enc.Offsets, n, "%q", s)
		require.Equal(t, uint(len(s)), enc.Offsets[n-1][1], "%q: last offset", s)

		ids, _ := tk.Encode(s, false)
		require.Equal(t, enc.IDs, ids, "%q", s)
		require.Equal(t, s, tk.Decode(ids, false))
	}
}

func TestTokenizer_EncodeEmpty(t *testing.T) {
	t.Parallel()

	tk, err := FromBytes(readMultilingual(t))
	require.NoError(t, err)
	defer tk.Close()

	ids, tokens := tk.Encode("", false)
	require.Nil(t, ids)
	require.Nil(t, tokens)
	require.Nil(t, tk.EncodeWithOptions("", false, WithReturnAllAttributes()).IDs)
}

func TestTokenizer_FromBytesWithTruncationPreservesNUL(t *testing.T) {
	t.Parallel()

	const maxLen = 16
	tk, err := FromBytesWithTruncation(readMultilingual(t), maxLen, TruncationDirectionRight)
	require.NoError(t, err)
	defer tk.Close()

	ids, _ := tk.Encode("\x00hello "+strings.Repeat("world ", 100), false)
	require.Len(t, ids, maxLen)
	require.True(t, strings.HasPrefix(tk.Decode(ids, false), "\x00hello"))
}

func TestFromFile(t *testing.T) {
	tk, err := FromFile("../data/bert-base-uncased.json")
	require.NoError(t, err)
	defer tk.Close()
	require.Equal(t, uint32(30522), tk.VocabSize())
}

func TestFromFile_Missing(t *testing.T) {
	tk, err := FromFile("../data/does-not-exist.json")
	require.Error(t, err)
	require.Nil(t, tk)
}
