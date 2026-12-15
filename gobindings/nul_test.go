package gobindings_test

import (
	"strings"
	"testing"

	"github.com/stretchr/testify/require"

	melody "github.com/cohere-ai/melody/gobindings"
	"github.com/cohere-ai/melody/gobindings/orderedjson"
)

func collectContent(t *testing.T, f melody.Filter, tokens ...string) string {
	t.Helper()
	var sb strings.Builder
	for _, tok := range tokens {
		res, err := f.WriteDecoded(tok)
		require.NoError(t, err)
		if res != nil && res.Content != nil {
			sb.WriteString(*res.Content)
		}
	}
	res, err := f.FlushPartials()
	require.NoError(t, err)
	if res != nil && res.Content != nil {
		sb.WriteString(*res.Content)
	}
	return sb.String()
}

func TestNUL_FilterDecodedTokenKeepsContent(t *testing.T) {
	t.Parallel()
	got := collectContent(t, melody.NewFilter(), "\x00", "hello\x00", "\x00world")
	require.Equal(t, "\x00hello\x00\x00world", got)
}

func TestNUL_FilterStopSequence(t *testing.T) {
	t.Parallel()
	got := collectContent(t, melody.NewFilter(melody.WithExclusiveStops([]string{"\x00STOP"})),
		"a\x00b", "c\x00STOP", "d")
	require.Equal(t, "a\x00bc", got)
}

func TestNUL_VisionText(t *testing.T) {
	t.Parallel()
	gen, err := melody.ParseVisionGeneration("a\x00b")
	require.NoError(t, err)
	require.Len(t, gen.Segments, 1)
	require.Equal(t, "a\x00b", gen.Segments[0].Text)
}

func TestNUL_RenderCMD4(t *testing.T) {
	t.Parallel()
	var doc orderedjson.Object
	require.NoError(t, doc.UnmarshalJSON([]byte(`{"text":"doc\u0000text"}`)))

	got, err := melody.RenderCMD4(melody.RenderCmd4Options{
		TemplateID:     strPtr("cmd4"),
		DevInstruction: strPtr("pre\x00amble"),
		Documents:      []orderedjson.Object{doc},
		Messages: []melody.Message{
			{Role: melody.RoleUser, Content: []melody.Content{{Type: melody.ContentText, Text: "before\x00after"}}},
			{Role: melody.RoleChatbot, ToolCalls: []melody.ToolCall{{ID: "0", Name: "search", Parameters: `{"q":"x\u0000y"}`}}},
		},
	})
	require.NoError(t, err)
	require.Contains(t, got, "<|START_TEXT|>pre\x00amble<|END_TEXT|>")
	require.Contains(t, got, "<|START_TEXT|>before\x00after<|END_TEXT|>")
	// Documents and tool call parameters are rendered as JSON, which escapes NUL.
	require.Contains(t, got, `{"text": "doc\u0000text"}`)
	require.Contains(t, got, `"parameters": {"q": "x\u0000y"}`)
}
