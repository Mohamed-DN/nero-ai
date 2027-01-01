"""Repository integrity tests: JSON/YAML Schemas, relative Markdown links, and OPSEC checks."""

from __future__ import annotations

import json
import re
import runpy
from pathlib import Path

import yaml
from jsonschema import validate

REPO_ROOT = Path(__file__).resolve().parents[1]


def test_all_json_and_yaml_manifests_conform_to_schemas() -> None:
    for p in REPO_ROOT.rglob("*.json"):
        if ".venv" in p.parts or "target" in p.parts:
            continue
        json.loads(p.read_text(encoding="utf-8"))

    for p in list(REPO_ROOT.rglob("*.yaml")) + list(REPO_ROOT.rglob("*.yml")):
        if ".venv" in p.parts or "target" in p.parts:
            continue
        yaml.safe_load(p.read_text(encoding="utf-8"))

    agent_schema = json.loads((REPO_ROOT / "agents/schema/agent.schema.json").read_text(encoding="utf-8"))
    agent_files = list((REPO_ROOT / "agents").glob("*/agent.yaml"))
    assert len(agent_files) >= 8
    for m in agent_files:
        validate(instance=yaml.safe_load(m.read_text(encoding="utf-8")), schema=agent_schema)

    skill_schema = json.loads((REPO_ROOT / "skills/schema/skill.schema.json").read_text(encoding="utf-8"))
    skill_files = list((REPO_ROOT / "skills").glob("**/skill.yaml"))
    assert len(skill_files) >= 2
    for m in skill_files:
        validate(instance=yaml.safe_load(m.read_text(encoding="utf-8")), schema=skill_schema)


def test_no_broken_relative_markdown_links() -> None:
    link_re = re.compile(r"\[[^\]]+\]\(([^)]+)\)")
    broken: list[str] = []
    for md in REPO_ROOT.rglob("*.md"):
        if ".venv" in md.parts or "target" in md.parts:
            continue
        text = md.read_text(encoding="utf-8")
        for match in link_re.finditer(text):
            target = match.group(1)
            if target.startswith(("http://", "https://", "#", "mailto:")):
                continue
            clean = target.split("#")[0]
            if not clean:
                continue
            resolved = (md.parent / clean).resolve()
            if not resolved.exists():
                broken.append(f"{md.relative_to(REPO_ROOT)} -> {target}")
    assert broken == [], f"Broken markdown links: {broken}"


def test_public_repo_opsec_no_private_corporate_identifiers() -> None:
    forbidden = re.compile(r"\b(" + "en" + "el|" + "ne" + "xi)\b", re.IGNORECASE)
    for f in REPO_ROOT.rglob("*"):
        if ".venv" in f.parts or "target" in f.parts or ".git" in f.parts:
            continue
        if f.is_file() and f.suffix in {".md", ".sql", ".rego", ".yaml", ".yml", ".json", ".py", ".rs", ".toml"}:
            txt = f.read_text(encoding="utf-8")
            assert not forbidden.search(txt), f"Corporate identifier leak in {f}"


def test_grafana_dashboards_are_written_from_their_description() -> None:
    grafana = REPO_ROOT / "infrastructure/observability/grafana"
    described = runpy.run_path(str(grafana / "build_dashboards.py"))["build"]()
    stored = grafana / "provisioning/dashboards/json"
    assert {p.name: p.read_text(encoding="utf-8") for p in stored.iterdir()} == described
    # Every measure that Sentinel offers is drawn, and nothing else.
    source = (REPO_ROOT / "crates/nero-control-plane/src/sentinel_history.rs").read_text(encoding="utf-8")
    offered = source.split("const MEASURES")[1].split("];")[0]
    assert set(re.findall(r'"([a-z_]+)"', offered)) == {
        name.removeprefix("nero_sentinel_")
        for name in re.findall(r"nero_sentinel_[a-z_]+", described["nero-databases.json"])
    } - {"target_up", "targets", "alert"}
