# ADR-0036: Work and Personal Memory

- **Status:** Accepted
- **Date:** 2027-01-01
- **Builds on:** [ADR-0028](0028-v1-wasm-sandbox-sse-streaming-and-full-pg19-durability.md), [ADR-0034](0034-sentinel-diagnosis-notes-and-approvals.md)

## Context
The operator wants NERO to use all its memory, only work, or only personal. A label in the page is not enough: what belongs to the other side must not reach the prompt, the answer, a tool or a log.

## Decision
1. **Every memory has one area:** `work`, `personal` or `unsorted`. So does every document, chat, goal, schedule and learned skill.
2. **One choice:** `all`, `work` or `personal`. It decides what is read and where new things are saved. It is kept in PostgreSQL. A server that cannot read it answers 503 and does not guess.
3. **A chat keeps the choice it began with.** Another choice opens a new chat, because the turns already in the prompt cannot be taken back. A request that names another area gets 409.
4. **The limit comes before the ranking.** Search sees only the allowed memories, so a hidden one cannot push others out or show through a score.
5. **PostgreSQL enforces it a second time.** Row security on memories, documents and chunks reads `app.allowed_areas`. A transaction that does not set it sees and writes nothing.
6. **Tools follow.** Database and workspace tools belong to work. An MCP server with no area is available only with all the memory.
7. **What is said with all the memory is saved as `unsorted`.** NERO does not guess the area. The operator sorts from the Memory page. Memories from before this change are unsorted too.
8. **The trace of a personal chat holds no text,** only its length. A chat with all the memory is traced in full.

## Alternatives
- **A separate database for each side:** the strongest wall, but reading both, moving a memory and every backup become harder. Row security gives the same answer in one store.
- **The model decides the area:** a mistake would put a private fact in a work chat, without anyone seeing it.
- **A filter in the page or after the search:** the other side has then already been read.

## Found and repaired on the way
- Only the oldest 500 memories were loaded at start. Now the latest 20,000.
- A memory replaced by a newer one came back after a restart.
- Each chat replaced the memory of the previous one with the same profile.
- What the `memory_write` tool and finished goals wrote was lost at restart.

## Consequences
- The two sides are apart inside one program and one database account. This protects against mixing, not against someone who controls the machine.
- Unsorted memories grow for an operator who always chooses all.
- A wrong area given by hand stays wrong until it is moved.
- **Upgrade:** apply migration 013 together with this version. An older `nero-apid` finds no memories after it.
- **Rollback:** run the statements at the top of the migration file and deploy the previous version. The areas given are lost.
