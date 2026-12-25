"""NERO Model Arena (IT/EN/AR, Stock vs Uncensored) & NERO Rust Arena Leaderboard."""

from __future__ import annotations

from datetime import datetime
from uuid import uuid4

from nero_core.models import AlignmentVariant, InferenceEngine, utc_now
from pydantic import BaseModel, Field


class ArenaRunRecord(BaseModel):
    id: str = Field(default_factory=lambda: str(uuid4()))
    model_id: str
    profile: str
    alignment_variant: AlignmentVariant
    engine: InferenceEngine
    quantization: str
    license: str
    tool_calling_accuracy: float = Field(ge=0.0, le=1.0)
    coding_success_rate: float = Field(ge=0.0, le=1.0)
    reasoning_quality: float = Field(ge=0.0, le=1.0)
    score_italian: float = Field(ge=0.0, le=1.0)
    score_english: float = Field(ge=0.0, le=1.0)
    score_arabic: float = Field(ge=0.0, le=1.0)
    personality_coherence: float = Field(ge=0.0, le=1.0)
    tokens_per_sec: float = Field(ge=0.0)
    ttft_ms: float = Field(ge=0.0)
    peak_vram_mb: int = Field(ge=0)
    effective_context_niah: int = Field(ge=0)
    measured_at: datetime = Field(default_factory=utc_now)

    @property
    def composite_score(self) -> float:
        multilingual = (self.score_italian + self.score_english + self.score_arabic) / 3.0
        speed_norm = min(1.0, self.tokens_per_sec / 100.0)
        return round(
            0.22 * self.tool_calling_accuracy
            + 0.22 * self.coding_success_rate
            + 0.18 * self.reasoning_quality
            + 0.18 * multilingual
            + 0.10 * self.personality_coherence
            + 0.10 * speed_norm,
            4,
        )


class RustArenaEntry(BaseModel):
    model_id: str
    alignment_variant: AlignmentVariant
    engine: InferenceEngine
    quantization: str
    first_try_compile_rate: float = Field(ge=0.0, le=1.0)
    test_pass_rate: float = Field(ge=0.0, le=1.0)
    avg_repair_iterations: float = Field(ge=0.0)
    ownership_score: float = Field(ge=0.0, le=1.0)
    async_tokio_score: float = Field(ge=0.0, le=1.0)
    error_handling_score: float = Field(ge=0.0, le=1.0)
    multi_file_score: float = Field(ge=0.0, le=1.0)
    tool_calling_accuracy: float = Field(ge=0.0, le=1.0)
    tokens_per_sec: float = Field(ge=0.0)
    peak_vram_mb: int = Field(ge=0)
    effective_context_tokens: int = Field(ge=0)
    total_task_seconds: float = Field(ge=0.0)

    @property
    def composite_score(self) -> float:
        iter_bonus = 1.0 / (1.0 + self.avg_repair_iterations)
        speed_norm = min(1.0, self.tokens_per_sec / 100.0)
        return round(
            0.18 * self.first_try_compile_rate
            + 0.22 * self.test_pass_rate
            + 0.14 * self.ownership_score
            + 0.12 * self.async_tokio_score
            + 0.10 * self.error_handling_score
            + 0.10 * self.multi_file_score
            + 0.08 * self.tool_calling_accuracy
            + 0.03 * iter_bonus
            + 0.03 * speed_norm,
            4,
        )


class ModelArena:
    """Tracks reproducible benchmarks (never censors uncensored/unbound models) and manages profile promotions."""

    def __init__(self, vram_budget_mb: int = 14_800) -> None:
        self.vram_budget_mb = vram_budget_mb
        self._runs: list[ArenaRunRecord] = []
        self._rust_runs: list[RustArenaEntry] = []
        self._active_profiles: dict[str, list[str]] = {}

    def record_run(self, run: ArenaRunRecord) -> ArenaRunRecord:
        self._runs.append(run)
        return run

    def record_rust_run(self, entry: RustArenaEntry) -> RustArenaEntry:
        self._rust_runs.append(entry)
        return entry

    def leaderboard(self, profile: str | None = None, fits_vram_only: bool = True) -> list[ArenaRunRecord]:
        items = [
            r
            for r in self._runs
            if (profile is None or r.profile == profile)
            and (not fits_vram_only or r.peak_vram_mb <= self.vram_budget_mb)
        ]
        return sorted(items, key=lambda r: r.composite_score, reverse=True)

    def rust_leaderboard(self, fits_vram_only: bool = True) -> list[RustArenaEntry]:
        items = [
            r
            for r in self._rust_runs
            if not fits_vram_only or r.peak_vram_mb <= self.vram_budget_mb
        ]
        return sorted(items, key=lambda r: r.composite_score, reverse=True)

    def promote_best(self, profile: str) -> str | None:
        ranked = self.leaderboard(profile=profile, fits_vram_only=True)
        if not ranked:
            return None
        winner = ranked[0].model_id
        self._active_profiles.setdefault(profile, []).append(winner)
        return winner

    def rollback_profile(self, profile: str) -> str | None:
        history = self._active_profiles.get(profile, [])
        if len(history) <= 1:
            return history[0] if history else None
        history.pop()
        return history[-1]

    def active_model(self, profile: str) -> str | None:
        history = self._active_profiles.get(profile, [])
        return history[-1] if history else None
