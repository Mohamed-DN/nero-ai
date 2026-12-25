-- =============================================================================
-- NERO AI v3.1 — Migration 006: Deep Security Hardening, Complete Memory RLS,
--                               MCP Tool Schema Pinning, Temporal Claim-Check
--                               & NERO Rust Arena Persistence
--
-- Remediates v3.1 Deep Audit findings:
--   B1: Removes spoofable `app.bypass_rls` GUC from memory.items RLS policy and
--       enables FORCE ROW LEVEL SECURITY on memory.embeddings and memory.links.
--   B2: Adds immutable-to-runtime `security.mcp_tool_pins` (OWASP ASI02/ASI04).
--   B5: Adds `execution.artifact_blobs` for Temporal Claim-Check Pattern (>64 KiB).
--   B7: Adds `arena.rust_runs` storing all 17 NERO Rust Arena metrics.
-- =============================================================================

BEGIN;

-- -----------------------------------------------------------------------------
-- 1. Fix B1: Eliminate spoofable `app.bypass_rls` GUC on memory.items!
--    Maintenance/backup operations MUST use a dedicated privileged DBA role
--    with BYPASSRLS rather than a session GUC settable by `nero_runtime`.
-- -----------------------------------------------------------------------------
DROP POLICY IF EXISTS memory_scope_isolation ON memory.items;

CREATE POLICY memory_scope_isolation ON memory.items
    USING (
        deleted_at IS NULL
        AND scope = ANY (
            string_to_array(coalesce(nullif(current_setting('app.allowed_scopes', true), ''), 'global'), ',')
        )
        AND (
            sensitivity = 'normal'
            OR current_setting('app.allow_private', true) = 'true'
        )
    )
    WITH CHECK (
        scope = ANY (
            string_to_array(coalesce(nullif(current_setting('app.allowed_scopes', true), ''), 'global'), ',')
        )
    );

-- -----------------------------------------------------------------------------
-- 2. Extend FORCE ROW LEVEL SECURITY to memory.embeddings AND memory.links
--    so unauthorized agents cannot leak private vectors or graph topology.
-- -----------------------------------------------------------------------------
ALTER TABLE memory.embeddings ENABLE ROW LEVEL SECURITY;
ALTER TABLE memory.embeddings FORCE ROW LEVEL SECURITY;

DROP POLICY IF EXISTS memory_embeddings_scope_isolation ON memory.embeddings;
CREATE POLICY memory_embeddings_scope_isolation ON memory.embeddings
    USING (
        EXISTS (SELECT 1 FROM memory.items i WHERE i.id = memory.embeddings.item_id)
    )
    WITH CHECK (
        EXISTS (SELECT 1 FROM memory.items i WHERE i.id = memory.embeddings.item_id)
    );

ALTER TABLE memory.links ENABLE ROW LEVEL SECURITY;
ALTER TABLE memory.links FORCE ROW LEVEL SECURITY;

DROP POLICY IF EXISTS memory_links_scope_isolation ON memory.links;
CREATE POLICY memory_links_scope_isolation ON memory.links
    USING (
        EXISTS (SELECT 1 FROM memory.items s WHERE s.id = memory.links.src_item_id)
        AND EXISTS (SELECT 1 FROM memory.items d WHERE d.id = memory.links.dst_item_id)
    )
    WITH CHECK (
        EXISTS (SELECT 1 FROM memory.items s WHERE s.id = memory.links.src_item_id)
        AND EXISTS (SELECT 1 FROM memory.items d WHERE d.id = memory.links.dst_item_id)
    );

-- -----------------------------------------------------------------------------
-- 3. ADR-0020: Cryptographic MCP Tool Descriptor SHA-256 Pinning
-- -----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS security.mcp_tool_pins (
    server_id          text NOT NULL,
    tool_name          text NOT NULL,
    descriptor_sha256  text NOT NULL,
    description_snap   text NOT NULL,
    schema_snap        jsonb NOT NULL,
    approved_by        text NOT NULL DEFAULT 'admin',
    pinned_at          timestamptz NOT NULL DEFAULT now(),
    revoked_at         timestamptz,
    PRIMARY KEY (server_id, tool_name)
);

-- -----------------------------------------------------------------------------
-- 4. ADR-0021: Temporal Claim-Check Artifact Blobs (keeps Temporal <2 MB)
-- -----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS execution.artifact_blobs (
    artifact_uri       text PRIMARY KEY,
    sha256             text NOT NULL,
    size_bytes         bigint NOT NULL CHECK (size_bytes >= 0),
    content_type       text NOT NULL DEFAULT 'application/octet-stream',
    run_id             text REFERENCES execution.runs(run_id) ON DELETE SET NULL,
    created_at         timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_artifact_blobs_run
    ON execution.artifact_blobs (run_id, created_at DESC);

-- -----------------------------------------------------------------------------
-- 5. NERO Rust Arena 17-Metric Persistence Table
-- -----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS arena.rust_runs (
    id                       uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    model_id                 text NOT NULL REFERENCES models.registry(model_id) ON DELETE CASCADE,
    engine                   text NOT NULL,
    quantization             text NOT NULL,
    alignment_variant        text NOT NULL,
    first_try_compile_rate   real NOT NULL CHECK (first_try_compile_rate BETWEEN 0.0 AND 1.0),
    test_pass_rate           real NOT NULL CHECK (test_pass_rate BETWEEN 0.0 AND 1.0),
    avg_repair_iterations    real NOT NULL CHECK (avg_repair_iterations >= 0.0),
    ownership_score          real NOT NULL CHECK (ownership_score BETWEEN 0.0 AND 1.0),
    architecture_score       real NOT NULL CHECK (architecture_score BETWEEN 0.0 AND 1.0),
    async_tokio_score        real NOT NULL CHECK (async_tokio_score BETWEEN 0.0 AND 1.0),
    error_handling_score     real NOT NULL CHECK (error_handling_score BETWEEN 0.0 AND 1.0),
    existing_repo_score      real NOT NULL CHECK (existing_repo_score BETWEEN 0.0 AND 1.0),
    multi_file_score         real NOT NULL CHECK (multi_file_score BETWEEN 0.0 AND 1.0),
    documentation_score      real NOT NULL CHECK (documentation_score BETWEEN 0.0 AND 1.0),
    generated_perf_score     real NOT NULL CHECK (generated_perf_score BETWEEN 0.0 AND 1.0),
    tokens_per_sec           real NOT NULL CHECK (tokens_per_sec >= 0.0),
    ttft_ms                  real NOT NULL CHECK (ttft_ms >= 0.0),
    peak_vram_mb             integer NOT NULL CHECK (peak_vram_mb >= 0),
    peak_ram_mb              integer NOT NULL CHECK (peak_ram_mb >= 0),
    effective_context_tokens integer NOT NULL CHECK (effective_context_tokens >= 0),
    tool_calling_accuracy    real NOT NULL CHECK (tool_calling_accuracy BETWEEN 0.0 AND 1.0),
    total_task_seconds       real NOT NULL CHECK (total_task_seconds >= 0.0),
    composite_score          real NOT NULL CHECK (composite_score BETWEEN 0.0 AND 1.0),
    measured_at              timestamptz NOT NULL DEFAULT now()
);

-- -----------------------------------------------------------------------------
-- 6. Least-Privilege Hardening for `nero_runtime` (NOBYPASSRLS):
--    Runtime may READ grants and MCP pins, and write artifact_blobs/rust_runs,
--    but can NEVER self-modify security.grants or security.mcp_tool_pins!
-- -----------------------------------------------------------------------------
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'nero_runtime') THEN
        GRANT SELECT ON security.mcp_tool_pins TO nero_runtime;
        GRANT SELECT, INSERT, UPDATE, DELETE ON execution.artifact_blobs TO nero_runtime;
        GRANT SELECT, INSERT, UPDATE, DELETE ON arena.rust_runs TO nero_runtime;

        -- Critical: agents/runtime can NEVER alter grants or pinned MCP hashes!
        REVOKE INSERT, UPDATE, DELETE ON security.grants FROM nero_runtime;
        REVOKE INSERT, UPDATE, DELETE ON security.mcp_tool_pins FROM nero_runtime;
    END IF;
END
$$;

COMMIT;
