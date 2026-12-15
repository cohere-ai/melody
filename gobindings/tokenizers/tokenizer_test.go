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

func TestFromFile_Missing(t *testing.T) {
	tk, err := FromFile("../data/does-not-exist.json")
	require.Error(t, err)
	require.Nil(t, tk)
}
