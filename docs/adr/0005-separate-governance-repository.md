# ADR-0005: Physical Separation of `nero-governance` Repository and Held-Out Evals

- **Status:** Accepted
- **Date:** 2026-12-25

## Context
`NERO Engineer`, `NERO Rust Engineer`, and `NERO Evolution` autonomously write code, open PRs, and optimize NERO itself. Storing OPA policies, signing public keys, or official held-out evaluation datasets inside the agent-writable `nero-ai` repository creates an unacceptable self-modification and eval-gaming vector.

## Decision
- In production, move OPA policies, autonomy rules, skill-signing public keys, and official held-out eval datasets into a physically separate repository (`nero-governance` under a separate admin organization).
- Grant zero write or PR permissions on `nero-governance` to any NERO service token.
- Load OPA policies exclusively as **cryptographically signed bundles** and verify held-out eval suites via SHA-256 before every evaluation run.

## Consequences
- **Pros:** Physical, non-bypassable separation of powers between proposer and verifier.
- **Cons:** Policy updates accompanying new tools require an explicit admin commit in `nero-governance`.
