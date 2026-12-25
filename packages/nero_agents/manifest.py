"""Declarative Agent Manifest Loader and A2A Agent Card Generator (ADR-0003 & ADR-0016)."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

import yaml
from jsonschema import validate
from nero_core.models import A2AAgentCard, AlignmentVariant, AutonomyLevel


class AgentManifestLoader:
    """Loads, schema-validates, and indexes declarative YAML agent manifests."""

    def __init__(self, repo_root: Path) -> None:
        self.repo_root = repo_root
        self.schema_path = repo_root / "agents" / "schema" / "agent.schema.json"
        self._schema = json.loads(self.schema_path.read_text(encoding="utf-8"))

    def load_all(self) -> dict[str, dict[str, Any]]:
        manifests: dict[str, dict[str, Any]] = {}
        agents_dir = self.repo_root / "agents"
        for yaml_path in sorted(agents_dir.glob("*/agent.yaml")):
            data = yaml.safe_load(yaml_path.read_text(encoding="utf-8"))
            validate(instance=data, schema=self._schema)
            name = data["metadata"]["name"]
            manifests[name] = data
        return manifests

    def build_a2a_cards(self) -> list[A2AAgentCard]:
        cards: list[A2AAgentCard] = []
        for manifest in self.load_all().values():
            meta = manifest["metadata"]
            spec = manifest["spec"]
            variants = [
                AlignmentVariant(v)
                for v in spec["model"].get("supported_variants", ["stock", "uncensored"])
            ]
            cards.append(
                A2AAgentCard(
                    agent_id=meta["name"],
                    version=meta["version"],
                    cognitive_role=meta.get("cognitive_role", "specialist"),
                    capabilities=spec.get("a2a_capabilities", []),
                    model_profile=spec["model"]["profile"],
                    supported_variants=variants,
                    autonomy_ceiling=AutonomyLevel(spec["autonomy"]),
                    can_spawn_specialists=spec.get("spawning", {}).get(
                        "can_spawn_specialists", False
                    ),
                )
            )
        return cards
