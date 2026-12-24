"""Render cmd5-no-call-ids like OpenAI-compatible servers (vLLM, transformers).

cmd5-no-call-ids is renderer v5.2: the model writes no tool call ids, and the serving
stack assigns them after parsing.
Tool results and citations show the ids the client sent, verbatim.

datatools_prompts.json holds prompts rendered by the Datatools v5.2 renderer, in
the chat message format of vLLM's Rust frontend (as in cohere-ai/vllm-cohere#1442).
The template must reproduce them byte for byte.
"""

import json
import re
from typing import Any

import pytest
from jinja2.exceptions import TemplateError

from test_jinja import Engine, render_template

TEMPLATE_DIR = "templates/jinja"
TEMPLATE_NAME = "cmd5-no-call-ids.jinja"
DATATOOLS_FIXTURES = "../cmd5_no_call_ids/datatools_prompts.json"

with open(DATATOOLS_FIXTURES) as f:
    DATATOOLS_CASES = json.load(f)


def to_openai_message(message: dict[str, Any]) -> dict[str, Any]:
    if message["role"] == "tool_response":
        return {
            "role": "tool",
            "tool_call_id": message["tool_call_id"],
            "content": message["content"],
        }
    if isinstance(message["content"], str):
        return message
    converted: dict[str, Any] = {"role": message["role"]}
    texts, tool_calls = [], []
    for part in message["content"]:
        if "Reasoning" in part:
            converted["reasoning"] = part["Reasoning"]["text"]
        if "Text" in part:
            texts.append(part["Text"]["text"])
        if "ToolCall" in part:
            tool_call = part["ToolCall"]
            tool_calls.append(
                {
                    "id": tool_call["id"],
                    "type": "function",
                    "function": {
                        "name": tool_call["name"],
                        "arguments": json.loads(tool_call["arguments"]),
                    },
                }
            )
    if texts:
        converted["content"] = "".join(texts)
    if tool_calls:
        converted["tool_calls"] = tool_calls
    return converted


def render(engine: Engine, **kwargs: Any) -> str:
    return render_template(
        TEMPLATE_DIR,
        TEMPLATE_NAME,
        engine,
        add_generation_prompt=True,
        bos_token="<BOS_TOKEN>",
        **kwargs,
    )


def tool_call(call_id: str, name: str, arguments: dict[str, Any]) -> dict[str, Any]:
    return {
        "id": call_id,
        "type": "function",
        "function": {"name": name, "arguments": arguments},
    }


def tool(name: str) -> dict[str, Any]:
    return {
        "type": "function",
        "function": {
            "name": name,
            "description": "",
            "parameters": {"type": "object", "properties": {}, "required": []},
        },
    }


@pytest.mark.parametrize("case", DATATOOLS_CASES, ids=lambda case: case["name"])
@pytest.mark.parametrize("engine", [Engine.JINJA2, Engine.MINIJINJA])
def test_matches_datatools(case: dict[str, Any], engine: Engine) -> None:
    rendered = render(
        engine,
        messages=[to_openai_message(m) for m in case["messages"]],
        tools=[{"type": "function", "function": t} for t in case["tools"]],
        **case["template_kwargs"],
    )
    assert rendered == case["expected"]


@pytest.mark.parametrize("engine", [Engine.JINJA2, Engine.MINIJINJA])
@pytest.mark.parametrize("regen_tool_call_ids", [True, False])
def test_parallel_results_render_in_call_order_with_verbatim_ids(
    engine: Engine, regen_tool_call_ids: bool
) -> None:
    """The model links results to calls by position, so the template puts results
    back in call order. regen_tool_call_ids has no effect: ids are never renumbered."""
    rendered = render(
        engine,
        messages=[
            {"role": "user", "content": "Convert 2026 and list my todos."},
            {
                "role": "assistant",
                "tool_calls": [
                    tool_call("call_8f3a", "wareki.convert", {"year": 2026}),
                    tool_call("call_26db", "todos", {}),
                ],
            },
            {"role": "tool", "tool_call_id": "call_26db", "content": '{"todo": "B"}'},
            {"role": "tool", "tool_call_id": "call_8f3a", "content": '{"era": "R8"}'},
        ],
        tools=[tool("wareki.convert"), tool("todos")],
        regen_tool_call_ids=regen_tool_call_ids,
    )
    assert (
        '<cofl:tool_calls><cofl:tool_call name="wareki_convert">'
        '<cofl:value name="year" type="json">2026</cofl:value></cofl:tool_call>'
        '<cofl:tool_call name="todos"></cofl:tool_call></cofl:tool_calls>'
    ) in rendered
    assert (
        '<cofl:tool_results><cofl:tool_result id="call_8f3a" is_error="false">'
        '<cofl:tool_result_item index="0">{"era": "R8"}</cofl:tool_result_item>'
        '</cofl:tool_result><cofl:tool_result id="call_26db" is_error="false">'
        '<cofl:tool_result_item index="0">{"todo": "B"}</cofl:tool_result_item>'
        "</cofl:tool_result></cofl:tool_results>"
    ) in rendered


@pytest.mark.parametrize("engine", [Engine.JINJA2, Engine.MINIJINJA])
def test_tool_names_are_sanitized_only_for_declared_tools(engine: Engine) -> None:
    rendered = render(
        engine,
        messages=[
            {"role": "user", "content": "Look up order 42."},
            {
                "role": "assistant",
                "tool_calls": [
                    tool_call("a", "orders.lookup", {}),
                    tool_call("b", "legacy.lookup", {}),
                ],
            },
        ],
        tools=[tool("orders.lookup")],
    )
    assert '{"name": "orders_lookup"' in rendered
    assert '<cofl:tool_call name="orders_lookup">' in rendered
    assert '<cofl:tool_call name="legacy.lookup">' in rendered


@pytest.mark.parametrize("engine", [Engine.JINJA2, Engine.MINIJINJA])
@pytest.mark.parametrize(
    "template_name",
    ["cmd4-v2.jinja", "cmd5.jinja", "cmd5-strict.jinja", "cmd5-no-escape.jinja"],
)
def test_tool_name_replacements_apply_to_tool_list_and_calls(
    engine: Engine, template_name: str
) -> None:
    """Other templates take tool_name_replacements as a kwarg; the tool list and
    the calls must agree on the rewritten name."""
    rendered = render_template(
        TEMPLATE_DIR,
        template_name,
        engine,
        add_generation_prompt=True,
        bos_token="<BOS_TOKEN>",
        messages=[
            {"role": "user", "content": "Look up order 42."},
            {"role": "assistant", "tool_calls": [tool_call("0", "orders.lookup", {})]},
            {"role": "tool", "tool_call_id": "0", "content": '{"status": "shipped"}'},
        ],
        tools=[tool("orders.lookup")],
        tool_name_replacements={".": "_"},
    )
    assert "orders.lookup" not in rendered
    assert '{"name": "orders_lookup"' in rendered
    assert rendered.count("orders_lookup") == 2


@pytest.mark.parametrize("engine", [Engine.JINJA2, Engine.MINIJINJA])
def test_tool_names_colliding_after_sanitization_are_rejected(engine: Engine) -> None:
    """Calls carry only the sanitized name, so two tools sharing one could not be
    told apart when parsing the model's calls."""
    with pytest.raises(
        TemplateError,
        match=re.escape(
            "Tool names 'wareki.convert' and 'wareki_convert' both become "
            "'wareki_convert' after sanitization."
        ),
    ):
        render(
            engine,
            messages=[{"role": "user", "content": "Convert 2026."}],
            tools=[tool("wareki.convert"), tool("todos"), tool("wareki_convert")],
        )


@pytest.mark.parametrize("engine", [Engine.JINJA2, Engine.MINIJINJA])
def test_reasoning_effort_renders_thinking_effort_line(engine: Engine) -> None:
    rendered = render(
        engine,
        messages=[{"role": "user", "content": "Hello!"}],
        reasoning_effort_level="high",
        platform_instruction_override="Custom platform instruction.",
    )
    assert "Custom platform instruction.\n\nThinking effort: high.\n\n" in rendered


@pytest.mark.parametrize("engine", [Engine.JINJA2, Engine.MINIJINJA])
def test_documents_turn_has_no_tool_call_id(engine: Engine) -> None:
    rendered = render(
        engine,
        messages=[{"role": "user", "content": "Summarize."}],
        documents=[{"data": {"content": "pdf chunk 1"}}],
    )
    assert '<cofl:tool_call name="direct-injected-document">' in rendered
    assert '<cofl:tool_result id="0" is_error="false">' in rendered
