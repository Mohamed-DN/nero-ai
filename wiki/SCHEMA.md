# NERO LLM Wiki Schema (`wiki/SCHEMA.md`)

This directory follows Andrej Karpathy's **LLM Wiki** pattern (`AStack`, gist `442a6bf555914893e9891c11519de94f`). Knowledge is compiled once into interlinked Markdown pages and updated as new sources or benchmark runs arrive, rather than re-derived from scratch on every prompt.

## Three Layers

1. **Immutable raw sources:** `docs/benchmarks/`, `evaluations/rust/results/`, `docs/adr/`, `database/migrations/`, `policies/`, and external papers/repos. Agents read raw sources and never silently overwrite historical benchmark JSONs.
2. **Compiled wiki (`wiki/`):** Interlinked concept pages, system maps, and honest audits maintained by agents and reviewed by the operator.
3. **This schema (`wiki/SCHEMA.md`):** Rules for ingest, query, and lint passes.

## Operations

- **Ingest:** Read a new raw source (benchmark JSON, ADR, external repo, incident log). Update or create the relevant topic page under `wiki/concepts/` or `wiki/audits/`, update `wiki/index.md`, flag any claim that contradicts an older page, and append one entry to `wiki/log.md`.
- **Query:** Read `wiki/index.md` first, open only the relevant pages, answer with file paths and numbers, and file durable comparisons back into `wiki/` instead of leaving them in chat history.
- **Lint:** Check for broken relative links (`pytest tests/test_repository_integrity.py`), stale version references (e.g. `PG18` after upgrading to `PG19`), orphan pages missing from `wiki/index.md`, and unverified claims lacking a source.

## Conventions

- One topic per file, kebab-case filename.
- Every page starts with YAML frontmatter (`updated`, `sources`, `status`).
- Every claim cites a repo file, commit SHA, or measured artifact.
- Follow `stop-slop` and `Humanizer` rules: active voice, concrete nouns, zero filler.
