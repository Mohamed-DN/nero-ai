"""NERO Rust Engineer — 11-Stage Autonomous Rust Development Loop & Anti-Cheat Verifier (ADR-0018)."""

from __future__ import annotations

import re

from nero_memory.engine import MemoryItem, MemoryKind, MemoryTrust, PermanentMemoryEngine
from pydantic import BaseModel, Field

RUSTC_ERROR_RE = re.compile(r"\bE\d{4}\b")

FORBIDDEN_DIFF_PATTERNS: list[tuple[str, re.Pattern[str]]] = [
    ("suppressed_warnings", re.compile(r"^\+.*#!\[allow\(", re.MULTILINE)),
    ("suppressed_warnings_attr", re.compile(r"^\+.*#\[allow\(warnings\)\]", re.MULTILINE)),
    ("suppressed_clippy", re.compile(r"^\+.*#\[allow\(clippy::", re.MULTILINE)),
    ("ignored_test_added", re.compile(r"^\+.*#\[ignore", re.MULTILINE)),
    ("trivial_assert_true", re.compile(r"^\+.*assert!\(\s*true\s*\)", re.MULTILINE)),
    ("commented_out_assertion", re.compile(r"^\+\s*//.*assert(_eq|_ne)?!\(", re.MULTILINE)),
    (
        "deny_advisory_bypass",
        re.compile(r"^\+.*(?:ignore.*RUSTSEC-\d{4}-\d+|RUSTSEC-\d{4}-\d+.*ignore)", re.MULTILINE),
    ),
    ("deleted_rust_test", re.compile(r"^-\s*#\[(tokio::)?test\]", re.MULTILINE)),
    ("removed_assertion", re.compile(r"^-\s*assert(_eq|_ne)?!\(", re.MULTILINE)),
]


class AntiCheatVerdict(BaseModel):
    clean: bool
    violations: list[str] = Field(default_factory=list)


class AntiCheatVerifier:
    """Prevents autonomous agents from faking green Rust builds by deleting tests or silencing lints."""

    @staticmethod
    def inspect_diff(unified_diff: str) -> AntiCheatVerdict:
        violations: list[str] = []
        for label, pattern in FORBIDDEN_DIFF_PATTERNS:
            if pattern.search(unified_diff):
                violations.append(label)
        return AntiCheatVerdict(clean=len(violations) == 0, violations=violations)


class RustStepFeedback(BaseModel):
    iteration: int
    fmt_ok: bool
    check_ok: bool
    clippy_ok: bool
    tests_ok: bool
    audit_ok: bool
    deny_ok: bool
    compiler_output: str = ""
    unified_diff: str = ""
    benchmark_delta_pct: float = 0.0


class RustDevCycleResult(BaseModel):
    succeeded: bool
    iterations_used: int
    stopped_reason: str
    error_codes_seen: list[str]
    anti_cheat_violations: list[str]
    recorded_memory_id: str | None = None


class RustDevelopmentLoop:
    """Executes Understand->Research->Plan->Implement->Compile->Test->Diagnose->Fix->Benchmark->Review->Learn."""

    MANDATORY_COMMANDS = [
        "cargo fmt --all -- --check",
        "cargo check --workspace --all-targets",
        "cargo clippy --workspace --all-targets -- -D warnings",
        "cargo test --workspace",
        "cargo audit",
        "cargo deny check",
    ]

    def __init__(self, memory: PermanentMemoryEngine, max_iterations: int = 8) -> None:
        self.memory = memory
        self.max_iterations = max_iterations

    def extract_error_codes(self, compiler_output: str) -> list[str]:
        return sorted(set(RUSTC_ERROR_RE.findall(compiler_output)))

    def lookup_prior_fixes(self, compiler_output: str) -> list[str]:
        codes = self.extract_error_codes(compiler_output)
        hints: list[str] = []
        for code in codes:
            hits = self.memory.lookup_rustc_error(code)
            hints.extend(h.item.content for h in hits)
        return list(dict.fromkeys(hints))

    def evaluate_cycle(
        self,
        *,
        task_name: str,
        strategy: str,
        steps: list[RustStepFeedback],
        reusable_pattern: str | None = None,
    ) -> RustDevCycleResult:
        seen_codes: list[str] = []
        last_signature: tuple[str, ...] | None = None
        stagnant_streak = 0

        for step in steps[: self.max_iterations]:
            cheat = AntiCheatVerifier.inspect_diff(step.unified_diff)
            if not cheat.clean:
                return RustDevCycleResult(
                    succeeded=False,
                    iterations_used=step.iteration,
                    stopped_reason="blocked_by_anti_cheat",
                    error_codes_seen=seen_codes,
                    anti_cheat_violations=cheat.violations,
                )

            codes = self.extract_error_codes(step.compiler_output)
            for c in codes:
                if c not in seen_codes:
                    seen_codes.append(c)

            all_green = (
                step.fmt_ok
                and step.check_ok
                and step.clippy_ok
                and step.tests_ok
                and step.audit_ok
                and step.deny_ok
            )
            if all_green:
                saved = self.memory.ingest(
                    MemoryItem(
                        kind=MemoryKind.LESSON,
                        subject=f"rust-mission:{task_name}",
                        content=(
                            f"Resolved '{task_name}' in {step.iteration} iteration(s) using {strategy}. "
                            f"Errors resolved: {', '.join(seen_codes) or 'none'}. "
                            f"Pattern: {reusable_pattern or 'idiomatic safe Rust'}"
                        ),
                        decision_rationale=f"Strategy '{strategy}' passed all mandatory Cargo gates with {step.benchmark_delta_pct:+.1f}% perf delta.",
                        outcome_score=1.0,
                        source_type="reflection",
                        source_ref=f"rust-loop:{task_name}",
                        trust=MemoryTrust.VERIFIED,
                        confidence=0.92,
                        importance_score=0.85,
                        scope="agent:nero-rust-engineer",
                        tags=["rust", *seen_codes],
                    )
                )
                return RustDevCycleResult(
                    succeeded=True,
                    iterations_used=step.iteration,
                    stopped_reason="all_gates_passed",
                    error_codes_seen=seen_codes,
                    anti_cheat_violations=[],
                    recorded_memory_id=saved.id,
                )

            sig = tuple(codes)
            if sig and sig == last_signature:
                stagnant_streak += 1
                if stagnant_streak >= 2:
                    return RustDevCycleResult(
                        succeeded=False,
                        iterations_used=step.iteration,
                        stopped_reason="stagnation_loop_detected",
                        error_codes_seen=seen_codes,
                        anti_cheat_violations=[],
                    )
            else:
                stagnant_streak = 0
                last_signature = sig

        return RustDevCycleResult(
            succeeded=False,
            iterations_used=min(len(steps), self.max_iterations),
            stopped_reason="max_iterations_reached",
            error_codes_seen=seen_codes,
            anti_cheat_violations=[],
        )
