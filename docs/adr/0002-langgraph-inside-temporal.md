# ADR-0002: Executing LangGraph Inside Temporal Without a Separate Checkpointer

- **Status:** Accepted
- **Date:** 2026-12-25

## Context
LangGraph provides expressive agentic state graphs (`StateGraph` and Functional API), while Temporal provides durable execution and distributed CPU/GPU task queues. As of October 30, 2026, Temporal's official Python integration (`temporalio-langgraph`) is Generally Available.

## Decision
- Execute LangGraph agent graphs directly inside Temporal via `temporalio-langgraph`.
- Map every non-deterministic node (LLM inference, tool gateway call, memory retrieval, OpenHands session) to a **Temporal Activity** with explicit retry policies, timeouts, and heartbeats.
- Do **not** configure a separate `PostgresSaver` LangGraph checkpointer in production.

## Consequences
- **Pros:** One durability substrate, unified replay/debugging in Temporal UI, clean separation of CPU vs GPU worker queues.
- **Cons:** Inline workflow graph routing must remain strictly deterministic.
