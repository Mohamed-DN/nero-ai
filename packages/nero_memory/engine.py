"""10-Dimension Bi-Temporal Permanent Memory Engine (ADR-0007).

Implements:
- Working Memory (volatile per-run buffer) + 9 persistent memory kinds
- Bi-temporal updates (valid_from/valid_to vs recorded_at)
- Provenance, confidence, decision_rationale, outcome_score
- Contradiction detection & semantic/lexical deduplication (A-MEM / Graphiti patterns)
- Quarantine anti-poisoning defense (untrusted cannot become active preference/procedure/autobiographical)
- Scope isolation (mirrors PostgreSQL FORCE ROW LEVEL SECURITY)
- Selective forgetting (exponential decay) & memory compression
- Hybrid RRF retrieval (vector cosine + token FTS + trigram overlap)
- Pre-seeded specialized Rust Knowledge Base indexed by rustc error codes
"""

from __future__ import annotations

import math
import re
from datetime import datetime, timedelta
from enum import StrEnum
from uuid import uuid4

from nero_core.models import utc_now
from pydantic import BaseModel, Field


class MemoryKind(StrEnum):
    EPISODE = "episode"
    FACT = "fact"
    PROCEDURE = "procedure"
    PREFERENCE = "preference"
    PROSPECTIVE = "prospective"
    LESSON = "lesson"
    AUTOBIOGRAPHICAL = "autobiographical"
    PROJECT = "project"
    SHARED_AGENT = "shared_agent"


class MemoryTrust(StrEnum):
    USER = "user"
    VERIFIED = "verified"
    INTERNAL = "internal"
    UNTRUSTED = "untrusted"

    @property
    def multiplier(self) -> float:
        return {
            MemoryTrust.USER: 1.25,
            MemoryTrust.VERIFIED: 1.15,
            MemoryTrust.INTERNAL: 1.00,
            MemoryTrust.UNTRUSTED: 0.70,
        }[self]


class MemoryStatus(StrEnum):
    QUARANTINED = "quarantined"
    ACTIVE = "active"
    SUPERSEDED = "superseded"
    COMPRESSED = "compressed"
    REJECTED = "rejected"


PRIVILEGED_KINDS = {
    MemoryKind.PREFERENCE,
    MemoryKind.PROCEDURE,
    MemoryKind.AUTOBIOGRAPHICAL,
}


class MemoryItem(BaseModel):
    id: str = Field(default_factory=lambda: str(uuid4()))
    kind: MemoryKind
    subject: str
    content: str
    decision_rationale: str | None = None
    outcome_score: float | None = Field(default=None, ge=-1.0, le=1.0)
    source_type: str = "conversation"
    source_ref: str = "session:local"
    trust: MemoryTrust = MemoryTrust.UNTRUSTED
    status: MemoryStatus = MemoryStatus.QUARANTINED
    confidence: float = Field(default=0.7, ge=0.0, le=1.0)
    importance_score: float = Field(default=0.5, ge=0.0, le=1.0)
    decay_rate: float = Field(default=0.02, ge=0.0)
    access_count: int = 0
    last_accessed_at: datetime = Field(default_factory=utc_now)
    compressed_into_id: str | None = None
    scope: str = "global"
    sensitivity: str = "normal"
    tags: list[str] = Field(default_factory=list)
    valid_from: datetime = Field(default_factory=utc_now)
    valid_to: datetime | None = None
    recorded_at: datetime = Field(default_factory=utc_now)
    superseded_by: str | None = None
    version: int = 1
    deleted_at: datetime | None = None
    embedding: list[float] | None = None


class MemoryLink(BaseModel):
    src_item_id: str
    dst_item_id: str
    relation: str  # supports | contradicts | supersedes | derived_from | compressed_from | related_to
    created_at: datetime = Field(default_factory=utc_now)


class MemorySearchResult(BaseModel):
    item: MemoryItem
    rrf_score: float
    citation: str


class WorkingMemoryBuffer(BaseModel):
    """Dimension 1 of 10: Volatile Working Memory living inside Temporal/LangGraph run state."""

    run_id: str
    active_objective: str
    scratchpad: list[str] = Field(default_factory=list)
    active_errors: list[str] = Field(default_factory=list)
    tainted: bool = False
    read_private_data: bool = False

    def note(self, text: str) -> None:
        self.scratchpad.append(text)


def _tokenize(text: str) -> set[str]:
    return {t for t in re.findall(r"[a-zA-Z0-9_:-]+", text.lower()) if len(t) >= 2}


def _trigrams(text: str) -> set[str]:
    cleaned = f"  {text.lower()}  "
    return {cleaned[i : i + 3] for i in range(max(0, len(cleaned) - 2))}


def _jaccard(a: set[str], b: set[str]) -> float:
    if not a or not b:
        return 0.0
    return len(a & b) / len(a | b)


def _cosine(a: list[float], b: list[float]) -> float:
    if not a or not b or len(a) != len(b):
        return 0.0
    dot = sum(x * y for x, y in zip(a, b, strict=True))
    na = math.sqrt(sum(x * x for x in a))
    nb = math.sqrt(sum(y * y for y in b))
    if na == 0.0 or nb == 0.0:
        return 0.0
    return dot / (na * nb)


class PermanentMemoryEngine:
    """In-process bi-temporal memory engine mirroring PostgreSQL 18 schema & FORCE RLS semantics."""

    def __init__(self, seed_rust_kb: bool = True) -> None:
        self._items: dict[str, MemoryItem] = {}
        self._links: list[MemoryLink] = []
        if seed_rust_kb:
            self._seed_rust_knowledge_base()

    def _seed_rust_knowledge_base(self) -> None:
        entries = [
            (
                "rustc:E0382",
                "Use of moved value (E0382): prefer borrowing (&T), cloning only small handles (Arc::clone), or restructuring ownership boundaries before spawning tasks.",
                ["rust", "ownership", "E0382"],
            ),
            (
                "rustc:E0502",
                "Mutable + immutable borrow overlap (E0502): narrow lexical scope of immutable borrows or split struct fields into disjoint references.",
                ["rust", "borrowing", "E0502"],
            ),
            (
                "rustc:E0597",
                "Borrowed value does not live long enough (E0597): tie output lifetimes explicitly ('a) to input slice or return owned data across async task boundaries.",
                ["rust", "lifetimes", "E0597"],
            ),
            (
                "rust:tokio-send",
                "Tokio spawn requires Send + 'static: never hold a std::sync::MutexGuard across an .await point; use tokio::sync::Mutex or drop guard before awaiting.",
                ["rust", "async", "tokio", "concurrency"],
            ),
            (
                "rust:error-handling",
                "Library crates should expose typed enums via thiserror with zero .unwrap() in production paths; distinguish retryable transient faults from fatal errors.",
                ["rust", "error-handling", "thiserror"],
            ),
        ]
        for subject, content, tags in entries:
            self.ingest(
                MemoryItem(
                    kind=MemoryKind.FACT,
                    subject=subject,
                    content=content,
                    source_type="manual",
                    source_ref="seed:rust-kb-v3",
                    trust=MemoryTrust.VERIFIED,
                    confidence=0.98,
                    importance_score=0.9,
                    decay_rate=0.0,
                    scope="global",
                    tags=tags,
                )
            )

    def ingest(self, item: MemoryItem) -> MemoryItem:
        """Ingests a memory with anti-poisoning quarantine, deduplication & contradiction handling."""
        # Protect autobiographical and user preferences from decay
        if item.kind in {MemoryKind.AUTOBIOGRAPHICAL, MemoryKind.PREFERENCE}:
            item.decay_rate = 0.0

        # Anti-poisoning: untrusted items ALWAYS start quarantined and can never auto-activate privileged kinds
        if item.trust == MemoryTrust.UNTRUSTED:
            item.status = MemoryStatus.QUARANTINED
        elif item.trust in {MemoryTrust.USER, MemoryTrust.VERIFIED}:
            item.status = MemoryStatus.ACTIVE
        elif item.kind in PRIVILEGED_KINDS:
            item.status = MemoryStatus.QUARANTINED
        else:
            item.status = MemoryStatus.ACTIVE

        # Check active items with identical subject + kind + scope for dedup or contradiction
        same_subject = [
            existing
            for existing in self._items.values()
            if existing.deleted_at is None
            and existing.valid_to is None
            and existing.status == MemoryStatus.ACTIVE
            and existing.subject == item.subject
            and existing.kind == item.kind
            and existing.scope == item.scope
        ]

        new_tokens = _tokenize(item.content)
        for existing in same_subject:
            overlap = _jaccard(new_tokens, _tokenize(existing.content))
            if overlap >= 0.85:
                # Semantic/lexical duplicate -> reinforce existing record instead of duplicating
                existing.confidence = min(1.0, max(existing.confidence, item.confidence) + 0.05)
                existing.access_count += 1
                existing.last_accessed_at = utc_now()
                return existing

            # Distinct claim on same subject -> contradiction / evolution
            if item.trust in {MemoryTrust.USER, MemoryTrust.VERIFIED} and item.status == MemoryStatus.ACTIVE:
                existing.valid_to = utc_now()
                existing.status = MemoryStatus.SUPERSEDED
                existing.superseded_by = item.id
                item.version = existing.version + 1
                self._links.append(
                    MemoryLink(src_item_id=item.id, dst_item_id=existing.id, relation="supersedes")
                )
            else:
                # Lower-trust contradiction goes to quarantine and logs explicit conflict edge
                item.status = MemoryStatus.QUARANTINED
                self._links.append(
                    MemoryLink(src_item_id=item.id, dst_item_id=existing.id, relation="contradicts")
                )

        self._items[item.id] = item
        return item

    def promote_quarantined(self, item_id: str, new_trust: MemoryTrust = MemoryTrust.VERIFIED) -> MemoryItem:
        item = self._items[item_id]
        if new_trust == MemoryTrust.UNTRUSTED and item.kind in PRIVILEGED_KINDS:
            raise ValueError("Untrusted items cannot be promoted to privileged memory kinds")
        item.trust = new_trust
        item.status = MemoryStatus.ACTIVE
        return item

    def forget(self, item_id: str, hard: bool = False) -> bool:
        if item_id not in self._items:
            return False
        if hard:
            del self._items[item_id]
            self._links = [
                lnk
                for lnk in self._links
                if lnk.src_item_id != item_id and lnk.dst_item_id != item_id
            ]
        else:
            self._items[item_id].deleted_at = utc_now()
        return True

    def compress_stale_episodes(
        self,
        older_than_days: int = 30,
        max_importance: float = 0.4,
        scope: str = "global",
    ) -> MemoryItem | None:
        """Compresses stale low-importance episodes into a single semantic summary with provenance."""
        cutoff = utc_now() - timedelta(days=older_than_days)
        stale = [
            it
            for it in self._items.values()
            if it.deleted_at is None
            and it.status == MemoryStatus.ACTIVE
            and it.kind == MemoryKind.EPISODE
            and it.scope == scope
            and it.importance_score <= max_importance
            and it.last_accessed_at <= cutoff
        ]
        if not stale:
            return None

        summary_text = " | ".join(f"{e.subject}: {e.content}" for e in stale)
        summary = MemoryItem(
            kind=MemoryKind.FACT,
            subject=f"compressed-episodes:{scope}",
            content=f"Compressed summary of {len(stale)} stale episodes: {summary_text}",
            source_type="dreaming",
            source_ref=f"compress:{len(stale)}",
            trust=MemoryTrust.INTERNAL,
            status=MemoryStatus.ACTIVE,
            confidence=0.8,
            importance_score=0.65,
            scope=scope,
            tags=["compressed"],
        )
        self._items[summary.id] = summary
        for ep in stale:
            ep.status = MemoryStatus.COMPRESSED
            ep.compressed_into_id = summary.id
            self._links.append(
                MemoryLink(src_item_id=summary.id, dst_item_id=ep.id, relation="compressed_from")
            )
        return summary

    def effective_retention(self, item: MemoryItem, now: datetime | None = None) -> float:
        """Ebbinghaus-inspired retention score modulated by importance and access count."""
        ref_now = now or utc_now()
        days = max(0.0, (ref_now - item.last_accessed_at).total_seconds() / 86400.0)
        stability = 1.0 + item.importance_score * 4.0 + math.log1p(item.access_count)
        return math.exp(-item.decay_rate * days / stability)

    def hybrid_search(
        self,
        query: str,
        *,
        allowed_scopes: list[str] | None = None,
        allow_private: bool = False,
        query_embedding: list[float] | None = None,
        kinds: list[MemoryKind] | None = None,
        limit: int = 10,
        rrf_k: int = 60,
    ) -> list[MemorySearchResult]:
        """Hybrid RRF search enforcing FORCE RLS scope/privacy rules and trust/decay weighting."""
        scopes = set(allowed_scopes or ["global"])
        q_tokens = _tokenize(query)
        q_trgms = _trigrams(query)

        candidates = [
            it
            for it in self._items.values()
            if it.deleted_at is None
            and it.status == MemoryStatus.ACTIVE
            and it.valid_to is None
            and it.scope in scopes
            and (it.sensitivity == "normal" or allow_private)
            and (kinds is None or it.kind in kinds)
        ]
        if not candidates:
            return []

        fts_scored = []
        trgm_scored = []
        vec_scored = []

        for it in candidates:
            haystack = f"{it.subject} {it.content} {it.decision_rationale or ''} {' '.join(it.tags)}"
            f_sim = _jaccard(q_tokens, _tokenize(haystack))
            t_sim = _jaccard(q_trgms, _trigrams(haystack))
            if f_sim > 0.0:
                fts_scored.append((it.id, f_sim))
            if t_sim > 0.05:
                trgm_scored.append((it.id, t_sim))
            if query_embedding is not None and it.embedding is not None:
                v_sim = _cosine(query_embedding, it.embedding)
                if v_sim > 0.0:
                    vec_scored.append((it.id, v_sim))

        fts_rank = {
            item_id: idx + 1
            for idx, (item_id, _) in enumerate(sorted(fts_scored, key=lambda x: x[1], reverse=True))
        }
        trgm_rank = {
            item_id: idx + 1
            for idx, (item_id, _) in enumerate(sorted(trgm_scored, key=lambda x: x[1], reverse=True))
        }
        vec_rank = {
            item_id: idx + 1
            for idx, (item_id, _) in enumerate(sorted(vec_scored, key=lambda x: x[1], reverse=True))
        }

        matched_ids = set(fts_rank) | set(trgm_rank) | set(vec_rank)
        results: list[MemorySearchResult] = []
        now = utc_now()

        for item_id in matched_ids:
            it = self._items[item_id]
            base_rrf = (
                (1.0 / (rrf_k + vec_rank[item_id]) if item_id in vec_rank else 0.0)
                + (1.0 / (rrf_k + fts_rank[item_id]) if item_id in fts_rank else 0.0)
                + (0.5 / (rrf_k + trgm_rank[item_id]) if item_id in trgm_rank else 0.0)
            )
            retention = self.effective_retention(it, now)
            score = (
                base_rrf
                * it.trust.multiplier
                * (0.60 + 0.20 * it.confidence + 0.20 * it.importance_score)
                * (0.5 + 0.5 * retention)
            )
            it.access_count += 1
            it.last_accessed_at = now
            citation = f"[mem:{it.id[:8]}|trust:{it.trust.value}|src:{it.source_ref}]"
            results.append(MemorySearchResult(item=it, rrf_score=score, citation=citation))

        results.sort(key=lambda r: r.rrf_score, reverse=True)
        return results[:limit]

    def add_link(self, src_item_id: str, dst_item_id: str, relation: str = "related_to") -> MemoryLink:
        """Creates an explicit Zettelkasten / HippoRAG graph edge between two memories."""
        if src_item_id == dst_item_id:
            raise ValueError("Self-links are disallowed")
        if src_item_id not in self._items or dst_item_id not in self._items:
            raise KeyError("Both source and destination memories must exist")
        link = MemoryLink(src_item_id=src_item_id, dst_item_id=dst_item_id, relation=relation)
        self._links.append(link)
        return link

    def multi_hop_ppr_search(
        self,
        query: str,
        *,
        allowed_scopes: list[str] | None = None,
        allow_private: bool = False,
        limit: int = 10,
        damping: float = 0.85,
        iterations: int = 12,
    ) -> list[MemorySearchResult]:
        """HippoRAG 2-inspired Personalized PageRank (PPR) multi-hop retrieval over `memory.links`.

        Combines seed Hybrid RRF scores with graph diffusion so indirect multi-hop facts
        linked to seed hits surface accurately without hallucination.
        """
        scopes = set(allowed_scopes or ["global"])
        seeds = self.hybrid_search(
            query,
            allowed_scopes=list(scopes),
            allow_private=allow_private,
            limit=limit,
        )
        if not seeds:
            return []

        eligible_ids = {
            it.id
            for it in self._items.values()
            if it.deleted_at is None
            and it.status == MemoryStatus.ACTIVE
            and it.valid_to is None
            and it.scope in scopes
            and (it.sensitivity == "normal" or allow_private)
        }
        if not eligible_ids:
            return []

        # Build undirected adjacency over active links within eligible RLS scopes
        adj: dict[str, list[str]] = {nid: [] for nid in eligible_ids}
        for lnk in self._links:
            if lnk.relation == "contradicts":
                continue
            if lnk.src_item_id in eligible_ids and lnk.dst_item_id in eligible_ids:
                adj[lnk.src_item_id].append(lnk.dst_item_id)
                adj[lnk.dst_item_id].append(lnk.src_item_id)

        # Normalize seed teleportation vector
        seed_total = sum(r.rrf_score for r in seeds) or 1.0
        teleport: dict[str, float] = {r.item.id: r.rrf_score / seed_total for r in seeds}
        scores: dict[str, float] = {nid: teleport.get(nid, 0.0) for nid in eligible_ids}

        for _ in range(iterations):
            next_scores = {nid: (1.0 - damping) * teleport.get(nid, 0.0) for nid in eligible_ids}
            for nid, neighbors in adj.items():
                if not neighbors:
                    next_scores[nid] += damping * scores[nid]
                else:
                    share = damping * scores[nid] / len(neighbors)
                    for nb in neighbors:
                        next_scores[nb] += share
            scores = next_scores

        ranked = sorted(
            ((nid, sc) for nid, sc in scores.items() if sc > 0.0),
            key=lambda x: x[1],
            reverse=True,
        )[:limit]

        results: list[MemorySearchResult] = []
        for nid, sc in ranked:
            it = self._items[nid]
            citation = f"[mem:{it.id[:8]}|trust:{it.trust.value}|src:{it.source_ref}]"
            results.append(MemorySearchResult(item=it, rrf_score=round(sc, 6), citation=citation))
        return results

    def lookup_rustc_error(self, error_code: str) -> list[MemorySearchResult]:
        return self.hybrid_search(
            f"rustc:{error_code} {error_code}",
            allowed_scopes=["global", "shared:agents", "agent:nero-rust-engineer"],
            limit=5,
        )

    def list_items(self, status: MemoryStatus | None = None) -> list[MemoryItem]:
        return [
            it
            for it in self._items.values()
            if it.deleted_at is None and (status is None or it.status == status)
        ]

    def list_links(self) -> list[MemoryLink]:
        return list(self._links)
