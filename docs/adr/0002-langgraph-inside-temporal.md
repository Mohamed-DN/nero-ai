# ADR-0002: Executing LangGraph Inside Temporal Without a Separate Checkpointer

- **Status:** Superseded in v0.8.0–v1.0.0 by the 100% pure-Rust `crates/nero-harness` ReAct loop (`ADR-0026`, `ADR-0028`). LangGraph remains optional via `adapters/python-ai-sdk/`.
- **Date:** 2026-12-25 (Superseded notice added 2026-12-29)

## Context
LangGraph provides expressive agentic state graphs (`StateGraph` and Functional API), while Temporal provides durable execution and distributed CPU/GPU task queues. As of October 30, 2026, Temporal's official Python integration (`temporalio-langgraph`) is Generally Available.

## Decision
- Execute LangGraph agent graphs directly inside Temporal via `temporalio-langgraph`.
- Map every non-deterministic node (LLM inference, tool gateway call, memory retrieval, OpenHands session) to a **Temporal Activity** with explicit retry policies, timeouts, and heartbeats.
- Do **not** configure a separate `PostgresSaver` LangGraph checkpointer in production.

## Consequences
- **Pros:** One durability substrate, unified replay/debugging in Temporal UI, clean separation of CPU vs GPU worker queues.
- **Cons:** Inline workflow graph routing must remain strictly deterministic.
