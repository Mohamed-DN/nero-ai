"""Persistent Digital Twin World Model with Blast-Radius Graph Traversal."""

from __future__ import annotations

from collections import deque
from datetime import datetime
from enum import StrEnum
from typing import Any
from uuid import uuid4

from nero_core.models import utc_now
from pydantic import BaseModel, Field


class WorldNodeType(StrEnum):
    PROJECT = "project"
    REPOSITORY = "repository"
    SERVER = "server"
    VM = "vm"
    CONTAINER = "container"
    DATABASE = "database"
    SERVICE = "service"
    DOCUMENT = "document"
    CALENDAR_EVENT = "calendar_event"
    HARDWARE = "hardware"


class WorldNode(BaseModel):
    external_key: str
    node_type: WorldNodeType
    name: str
    status: str = "healthy"
    properties: dict[str, Any] = Field(default_factory=dict)
    last_observed: datetime = Field(default_factory=utc_now)


class WorldEdge(BaseModel):
    src_key: str
    relation_type: str  # runs_on | depends_on | backs_up_to | monitors | owns
    dst_key: str
    valid_from: datetime = Field(default_factory=utc_now)
    valid_to: datetime | None = None


class WorldEvent(BaseModel):
    id: str = Field(default_factory=lambda: str(uuid4()))
    node_key: str | None = None
    event_type: str
    severity: str = "info"  # info | warning | critical
    payload: dict[str, Any] = Field(default_factory=dict)
    processed: bool = False
    occurred_at: datetime = Field(default_factory=utc_now)


class WorldModel:
    """In-memory / repository-backed Digital Twin graph of the user's infrastructure & projects."""

    def __init__(self) -> None:
        self._nodes: dict[str, WorldNode] = {}
        self._edges: list[WorldEdge] = []
        self._events: list[WorldEvent] = []

    def upsert_node(self, node: WorldNode) -> WorldNode:
        node.last_observed = utc_now()
        self._nodes[node.external_key] = node
        return node

    def get_node(self, external_key: str) -> WorldNode | None:
        return self._nodes.get(external_key)

    def list_nodes(self, node_type: WorldNodeType | None = None) -> list[WorldNode]:
        if node_type is None:
            return list(self._nodes.values())
        return [n for n in self._nodes.values() if n.node_type == node_type]

    def link(self, src_key: str, relation_type: str, dst_key: str) -> WorldEdge:
        if src_key == dst_key:
            raise ValueError("Self-referential edges are disallowed")
        if src_key not in self._nodes or dst_key not in self._nodes:
            raise KeyError("Both source and destination nodes must exist in WorldModel")
        edge = WorldEdge(src_key=src_key, relation_type=relation_type, dst_key=dst_key)
        self._edges.append(edge)
        return edge

    def record_event(self, event: WorldEvent) -> WorldEvent:
        self._events.append(event)
        if event.node_key and event.node_key in self._nodes and event.severity == "critical":
            self._nodes[event.node_key].status = "degraded"
        return event

    def unprocessed_events(self) -> list[WorldEvent]:
        return [e for e in self._events if not e.processed]

    def mark_event_processed(self, event_id: str) -> None:
        for e in self._events:
            if e.id == event_id:
                e.processed = True
                return

    def compute_blast_radius(self, target_key: str) -> list[str]:
        """BFS over reverse `depends_on`/`runs_on` edges to discover every impacted downstream node."""
        if target_key not in self._nodes:
            return []
        impacted: list[str] = []
        visited = {target_key}
        queue: deque[str] = deque([target_key])

        while queue:
            current = queue.popleft()
            for edge in self._edges:
                if (
                    edge.valid_to is None
                    and edge.dst_key == current
                    and edge.relation_type in {"depends_on", "runs_on"}
                    and edge.src_key not in visited
                ):
                    visited.add(edge.src_key)
                    impacted.append(edge.src_key)
                    queue.append(edge.src_key)
        return impacted
