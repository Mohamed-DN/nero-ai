"""Deterministic Context Compiler for NERO AI v3 (ADR-0013).

Compiles stable cacheable identity prefixes + token-budgeted Goals, World Model,
10D Memory citations, matched Active Skills, and Working State.
"""

from __future__ import annotations

import hashlib

from pydantic import BaseModel, Field


def estimate_tokens(text: str) -> int:
    """Fast deterministic token estimator (~4 chars/token conservative upper bound)."""
    if not text:
        return 0
    return max(1, (len(text) + 3) // 4)


class ContextSection(BaseModel):
    name: str
    priority: int  # 0 = highest (immutable prefix), larger = pruned first
    content: str
    citations: list[str] = Field(default_factory=list)
    cacheable_prefix: bool = False


class CompilationReport(BaseModel):
    total_budget_tokens: int
    used_tokens: int
    prefix_cache_hash: str
    included_sections: list[str]
    truncated_sections: list[str]
    dropped_sections: list[str]
    citation_count: int
    context_efficiency: float


class CompiledContext(BaseModel):
    prompt: str
    citations: list[str]
    report: CompilationReport


class ContextCompiler:
    """Token-budgeted prompt compiler preserving byte-stable prefix hashes for KV cache reuse."""

    def __init__(self, max_context_tokens: int = 32_768, reserve_output_tokens: int = 4_096) -> None:
        if reserve_output_tokens >= max_context_tokens:
            raise ValueError("reserve_output_tokens must be strictly less than max_context_tokens")
        self.max_context_tokens = max_context_tokens
        self.reserve_output_tokens = reserve_output_tokens

    def compile(self, sections: list[ContextSection]) -> CompiledContext:
        budget = self.max_context_tokens - self.reserve_output_tokens
        # Sort stably: cacheable prefix sections first, then ascending priority
        ordered = sorted(sections, key=lambda s: (0 if s.cacheable_prefix else 1, s.priority))

        used = 0
        rendered_parts: list[str] = []
        prefix_parts: list[str] = []
        included: list[str] = []
        truncated: list[str] = []
        dropped: list[str] = []
        citations: list[str] = []

        for sec in ordered:
            header = f"## [{sec.name.upper()}]\n"
            block = f"{header}{sec.content.strip()}\n"
            tokens = estimate_tokens(block)

            if used + tokens <= budget:
                rendered_parts.append(block)
                if sec.cacheable_prefix:
                    prefix_parts.append(block)
                used += tokens
                included.append(sec.name)
                citations.extend(sec.citations)
            else:
                remaining = budget - used
                suffix = "\n...[truncated by context budget]\n"
                overhead_tokens = estimate_tokens(header) + estimate_tokens(suffix) + 1
                if remaining > overhead_tokens + 8 and not sec.cacheable_prefix:
                    max_chars = max(0, (remaining - overhead_tokens) * 4)
                    snippet = sec.content.strip()[:max_chars]
                    trimmed_block = f"{header}{snippet}{suffix}"
                    trimmed_tokens = estimate_tokens(trimmed_block)
                    while trimmed_tokens > remaining and max_chars > 0:
                        max_chars = max(0, max_chars - 4)
                        trimmed_block = f"{header}{sec.content.strip()[:max_chars]}{suffix}"
                        trimmed_tokens = estimate_tokens(trimmed_block)
                    rendered_parts.append(trimmed_block)
                    used += trimmed_tokens
                    included.append(sec.name)
                    truncated.append(sec.name)
                    citations.extend(sec.citations)
                else:
                    dropped.append(sec.name)

        prefix_hash = hashlib.sha256("".join(prefix_parts).encode("utf-8")).hexdigest()[:16]
        prompt = "\n".join(rendered_parts)
        efficiency = round(min(1.0, used / max(1, budget)), 4)

        return CompiledContext(
            prompt=prompt,
            citations=list(dict.fromkeys(citations)),
            report=CompilationReport(
                total_budget_tokens=budget,
                used_tokens=used,
                prefix_cache_hash=prefix_hash,
                included_sections=included,
                truncated_sections=truncated,
                dropped_sections=dropped,
                citation_count=len(set(citations)),
                context_efficiency=efficiency,
            ),
        )
