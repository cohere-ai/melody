package gobindings

import (
	"encoding/json"
	"os"
	"path/filepath"
	"runtime"
	"testing"

	"github.com/stretchr/testify/require"

	"github.com/cohere-ai/melody/gobindings/orderedjson"
)

type templateTest struct {
	name   string
	input  []byte
	output string
}

func readTemplatingTestCases(t *testing.T, version string) []templateTest {
	t.Helper()
	var cases []templateTest
	// Find the root directory (project root)
	_, filename, _, ok := runtime.Caller(1)
	require.True(t, ok)
	curDir := filepath.Dir(filename)
	// Find the tests/templating/<version> directory
	testDir := filepath.Join(curDir, "..", "tests", "templating", version)
	entries, err := os.ReadDir(testDir)
	require.NoError(t, err)
	for _, entry := range entries {
		if !entry.IsDir() {
			continue
		}
		dir := filepath.Join(testDir, entry.Name())
		inputPath := filepath.Join(dir, "input.json")
		outputPath := filepath.Join(dir, "output.txt")
		input, err1 := os.ReadFile(inputPath)
		output, err2 := os.ReadFile(outputPath)
		require.NoError(t, err1)
		require.NoError(t, err2)
		cases = append(cases, struct {
			name   string
			input  []byte
			output string
		}{
			name:   entry.Name(),
			input:  input,
			output: string(output),
		})
	}
	return cases
}

func TestTemplating_RenderCMD3_DirCases(t *testing.T) {
	t.Parallel()
	cases := readTemplatingTestCases(t, "cmd3")
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			t.Parallel()
			var opts RenderCmd3Options
			err := json.Unmarshal(tc.input, &opts)
			require.NoError(t, err)
			got, err := RenderCMD3(opts)
			require.NoError(t, err)
			require.Equal(t, tc.output, got)
		})
	}
}

func TestTemplating_RenderCMD4_DirCases(t *testing.T) {
	t.Parallel()
	cases := readTemplatingTestCases(t, "cmd4")
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			t.Parallel()
			var opts RenderCmd4Options
			err := json.Unmarshal(tc.input, &opts)
			require.NoError(t, err)
			got, err := RenderCMD4(opts)
			require.NoError(t, err)
			require.Equal(t, tc.output, got)
		})
	}
}

func TestTemplating_RenderCMD3_DirCases_Jinja(t *testing.T) {
	t.Parallel()
	cases := readTemplatingTestCases(t, "cmd3")
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			t.Parallel()
			var opts RenderCmd3Options
			err := json.Unmarshal(tc.input, &opts)
			require.NoError(t, err)
			opts.UseJinja = true
			got, err := RenderCMD3(opts)
			require.NoError(t, err)
			require.Equal(t, cmd3V1JinjaExpected(opts, tc.output), got)
		})
	}
}

// cmd3V1JinjaExpected adjusts a liquid fixture for the cmd3-v1 jinja template. To improve
// behavior, the jinja template has been updated to open the response when there are no
// tools, reasoning is not enabled and the caller gives no response prefix.
func cmd3V1JinjaExpected(opts RenderCmd3Options, liquidOutput string) string {
	reasoningEnabled := opts.ReasoningType != nil && *opts.ReasoningType == ReasoningTypeEnabled
	hasResponsePrefix := opts.ResponsePrefix != nil && *opts.ResponsePrefix != ""
	if opts.TemplateJinja != "" || len(opts.AvailableTools) > 0 || reasoningEnabled || hasResponsePrefix {
		return liquidOutput
	}
	return liquidOutput + "<|START_RESPONSE|>"
}

func TestTemplating_RenderCMD4_DirCases_Jinja(t *testing.T) {
	t.Parallel()
	cases := readTemplatingTestCases(t, "cmd4")
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			t.Parallel()
			var opts RenderCmd4Options
			err := json.Unmarshal(tc.input, &opts)
			require.NoError(t, err)
			opts.UseJinja = true
			got, err := RenderCMD4(opts)
			require.NoError(t, err)
			require.Equal(t, tc.output, got)
		})
	}
}

func TestTemplating_RenderCMD5_DirCases(t *testing.T) {
	t.Parallel()
	cases := readTemplatingTestCases(t, "jinja/cmd5")
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			t.Parallel()
			var opts RenderCmd5Options
			err := json.Unmarshal(tc.input, &opts)
			require.NoError(t, err)
			got, err := RenderCMD5(opts)
			require.NoError(t, err)
			require.Equal(t, tc.output, got)
		})
	}
}

func TestTemplating_RenderCMD4_NULBytes(t *testing.T) {
	t.Parallel()
	var doc orderedjson.Object
	require.NoError(t, doc.UnmarshalJSON([]byte(`{"text":"doc\u0000text"}`)))
	templateID, devInstruction := "cmd4", "pre\x00amble"

	got, err := RenderCMD4(RenderCmd4Options{
		TemplateID:     &templateID,
		DevInstruction: &devInstruction,
		Documents:      []orderedjson.Object{doc},
		Messages: []Message{
			{Role: RoleUser, Content: []Content{{Type: ContentText, Text: "before\x00after"}}},
			{Role: RoleChatbot, ToolCalls: []ToolCall{{ID: "0", Name: "search", Parameters: `{"q":"x\u0000y"}`}}},
		},
	})
	require.NoError(t, err)
	require.Contains(t, got, "<|START_TEXT|>pre\x00amble<|END_TEXT|>")
	require.Contains(t, got, "<|START_TEXT|>before\x00after<|END_TEXT|>")
	// Documents and tool call parameters are rendered as JSON, which escapes NUL.
	require.Contains(t, got, `{"text": "doc\u0000text"}`)
	require.Contains(t, got, `"parameters": {"q": "x\u0000y"}`)
}
