"""cmd5-reasoningeffort: Command 5 under datatools' renderer v5.1+reasoningeffort.

The golden cases in ../cmd5_reasoningeffort are datatools renders from
co/renderer-compare (see each case's source.json). hive_route_* holds what Hive
sends when it renders the clause into the platform text itself; kwarg_* holds
what a client sending only reasoning_effort_level gets, for a trajectory
without a default preamble.
"""

import os
from os.path import isdir, join
from typing import Any

import pytest

from test_jinja import Engine, read_test_data, render_template

TEMPLATE_DIR = "templates/jinja"
TEMPLATE_NAME = "cmd5-reasoningeffort.jinja"
CMD5_TEMPLATE_NAME = "cmd5.jinja"
GOLDEN_DIR = "../cmd5_reasoningeffort"
CMD5_CASES_DIR = "../cmd5"
ENGINES = [Engine.JINJA2, Engine.MINIJINJA]

GOLDEN_CASES = sorted(
    case for case in os.listdir(GOLDEN_DIR) if isdir(join(GOLDEN_DIR, case))
)
CMD5_CASES = sorted(
    join(CMD5_CASES_DIR, case, input_file)
    for case in os.listdir(CMD5_CASES_DIR)
    if isdir(join(CMD5_CASES_DIR, case))
    for input_file in os.listdir(join(CMD5_CASES_DIR, case))
    if input_file.startswith("openai_input") and input_file.endswith(".json")
)


def _render(engine: Engine, template_name: str = TEMPLATE_NAME, **kwargs: Any) -> str:
    return render_template(TEMPLATE_DIR, template_name, engine, **kwargs)


def _base_kwargs(**kwargs: Any) -> dict[str, Any]:
    return {
        "messages": [
            {"role": "system", "content": "Developer instruction."},
            {"role": "user", "content": "Solve it."},
        ],
        "add_generation_prompt": True,
        "bos_token": "<BOS_TOKEN>",
        **kwargs,
    }


def test_golden_cases_found() -> None:
    assert {case.split("_")[0] for case in GOLDEN_CASES} == {"hive", "kwarg"}


@pytest.mark.parametrize("case", GOLDEN_CASES)
@pytest.mark.parametrize("engine", ENGINES)
def test_matches_datatools(case: str, engine: Engine) -> None:
    test_data = read_test_data(join(GOLDEN_DIR, case, "input.json"))
    with open(join(GOLDEN_DIR, case, "output.txt")) as f:
        expected = f.read()

    assert _render(engine, **test_data) == expected
    if case.startswith("hive_route"):
        # The released cmd5 ignores the effort, so Hive's text reaches the model as is.
        assert _render(engine, CMD5_TEMPLATE_NAME, **test_data) == expected


@pytest.mark.parametrize("engine", ENGINES)
@pytest.mark.parametrize("level", ["low", "medium", "high", "max"])
def test_level_renders_once_between_platform_and_developer_text(
    level: str, engine: Engine
) -> None:
    rendered = _render(
        engine,
        **_base_kwargs(
            platform_instruction_override="Platform instruction.",
            reasoning_effort_level=level,
        ),
    )
    clause = f"Thinking effort: {level}."

    assert rendered.count(clause) == 1
    assert rendered.index("Platform instruction.") < rendered.index(clause)
    assert rendered.index(clause) < rendered.index("Developer instruction.")


@pytest.mark.parametrize("engine", ENGINES)
@pytest.mark.parametrize(
    "level, rendered_level",
    [
        (0, "0.0"),
        (0.25, "0.25"),
        (0.75, "0.75"),
        (0.999, "0.999"),
        (1, "1.0"),
        (1.0, "1.0"),
    ],
)
def test_numeric_level_renders_like_datatools(
    level: float, rendered_level: str, engine: Engine
) -> None:
    # Datatools types the level as a float and formats it with str(): 1 reads "1.0".
    rendered = _render(engine, **_base_kwargs(reasoning_effort_level=level))

    assert rendered.count(f"Thinking effort: {rendered_level}.") == 1


@pytest.mark.parametrize("engine", ENGINES)
def test_no_clause_with_reasoning_off(engine: Engine) -> None:
    # Datatools only takes a level with reasoning on.
    rendered = _render(
        engine, **_base_kwargs(reasoning_effort="none", reasoning_effort_level="high")
    )

    assert "Thinking effort" not in rendered


@pytest.mark.parametrize("engine", ENGINES)
def test_prerendered_clause_is_not_duplicated(engine: Engine) -> None:
    platform = "Platform instruction.\n\nThinking effort: high.\n\nDefault instruction."
    rendered = _render(
        engine,
        **_base_kwargs(
            platform_instruction_override=platform,
            reasoning_effort_level="high",
            reasoning_effort_instruction_rendered=True,
        ),
    )

    assert rendered.count("Thinking effort: high.") == 1
    assert rendered.index("Thinking effort: high.") < rendered.index(
        "Default instruction."
    )


@pytest.mark.parametrize("input_file", CMD5_CASES)
@pytest.mark.parametrize("engine", ENGINES)
def test_without_a_level_renders_like_cmd5(input_file: str, engine: Engine) -> None:
    test_data = read_test_data(input_file)

    assert _render(engine, **test_data) == _render(
        engine, CMD5_TEMPLATE_NAME, **test_data
    )
