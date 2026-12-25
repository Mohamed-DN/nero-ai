"""NERO Reflex — Always-On Low-Latency CPU Router & Event Triage (ADR-0006 & ADR-0013)."""

from __future__ import annotations

from pydantic import BaseModel


class ReflexDecision(BaseModel):
    target_agent: str
    target_queue: str  # cpu | sandbox | gpu-interactive | gpu-general | gpu-coder
    urgency: float
    requires_gpu: bool
    category: str
    rationale: str


class ReflexRouter:
    """Fast deterministic + CPU-SLM-backed router operational 24/7 even when GPU is offline."""

    def classify(self, text: str, channel: str = "web") -> ReflexDecision:
        low = text.lower()

        if any(k in low for k in ("cargo", "rustc", "borrow checker", "clippy", "tokio", "crate", "rust")):
            return ReflexDecision(
                target_agent="nero-rust-engineer",
                target_queue="gpu-coder",
                urgency=0.80,
                requires_gpu=True,
                category="rust_engineering",
                rationale="Detected Rust/Cargo/Tokio engineering workload",
            )

        if any(k in low for k in ("proxmox", "postgres", "oracle", "pgbackrest", "backup", "bloat", "autovacuum")):
            return ReflexDecision(
                target_agent="nero-ops",
                target_queue="gpu-general",
                urgency=0.85 if "fail" in low or "down" in low else 0.65,
                requires_gpu=True,
                category="aiops_dba",
                rationale="Detected Proxmox/Database operations workload",
            )

        if any(k in low for k in ("paper", "arxiv", "hugging face", "benchmark", "compare model", "cve")):
            return ReflexDecision(
                target_agent="nero-researcher",
                target_queue="cpu",
                urgency=0.60,
                requires_gpu=False,
                category="research",
                rationale="Initial web/registry discovery runs on CPU before GPU synthesis",
            )

        if any(k in low for k in ("improve yourself", "self-improve", "optimize prompt", "skill factory", "arena")):
            return ReflexDecision(
                target_agent="nero-evolution",
                target_queue="gpu-coder",
                urgency=0.55,
                requires_gpu=True,
                category="recursive_self_improvement",
                rationale="Directed to 11-stage RSI Evolution Engine",
            )

        if any(k in low for k in ("ping", "health", "status", "heartbeat")):
            return ReflexDecision(
                target_agent="nero-reflex",
                target_queue="cpu",
                urgency=0.30,
                requires_gpu=False,
                category="telemetry_reflex",
                rationale="Handled directly on CPU with zero GPU wakeups",
            )

        return ReflexDecision(
            target_agent="nero-core",
            target_queue="gpu-interactive" if channel == "voice" else "gpu-general",
            urgency=0.90 if channel == "voice" else 0.70,
            requires_gpu=True,
            category="core_deliberation",
            rationale="General reasoning or multi-step mission routed to NERO Core",
        )
