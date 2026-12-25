-- =============================================================================
-- NERO AI v3 — Migration 002: 10-Dimension Bitemporal Permanent Memory Engine
-- Fixes v2 Audit items A2 (FORCE RLS), A4 (partitioned embeddings per model_id,
-- hnsw.iterative_scan, pg_trgm, decay/compression, decision rationale, 10 types)
-- =============================================================================

BEGIN;

-- -----------------------------------------------------------------------------
-- memory.items: unified physical store for persistent cognitive memory dimensions
-- (Working Memory lives in Temporal/LangGraph state; the other 9 live here)
-- -----------------------------------------------------------------------------
CREATE TABLE memory.items (
    id                 uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    kind               text NOT NULL CHECK (kind IN (
                           'episode',          -- Episodic Memory
                           'fact',             -- Semantic Memory
                           'procedure',        -- Procedural Memory (drafts before Skill promotion)
                           'preference',       -- Personal Memory
                           'prospective',      -- Prospective Memory (linked to Temporal Schedules)
                           'lesson',           -- Reflective Memory
                           'autobiographical', -- Autobiographical Memory (NERO identity & milestones)
                           'project',          -- Project Memory
                           'shared_agent'      -- Shared Agent Memory / Blackboard persistence
                       )),
    subject            text,
    content            text NOT NULL,
    decision_rationale text,                        -- WHY a decision was made
    outcome_score      real CHECK (outcome_score IS NULL OR outcome_score BETWEEN -1.0 AND 1.0),
    content_tsv        tsvector GENERATED ALWAYS AS (
                           to_tsvector('simple', coalesce(subject, '') || ' ' || content || ' ' || coalesce(decision_rationale, ''))
                       ) STORED,

    -- Provenance & Anti-Poisoning
    source_type        text NOT NULL CHECK (source_type IN (
                           'conversation', 'tool_result', 'document', 'web',
                           'reflection', 'dreaming', 'manual', 'agent_collaboration'
                       )),
    source_ref         text NOT NULL,
    trust              text NOT NULL DEFAULT 'untrusted' CHECK (trust IN (
                           'user', 'verified', 'internal', 'untrusted'
                       )),
    status             text NOT NULL DEFAULT 'quarantined' CHECK (status IN (
                           'quarantined', 'active', 'superseded', 'compressed', 'rejected'
                       )),
    confidence         real NOT NULL DEFAULT 0.50 CHECK (confidence BETWEEN 0.0 AND 1.0),

    -- Selective Forgetting, Importance & Compression
    importance_score   real NOT NULL DEFAULT 0.50 CHECK (importance_score BETWEEN 0.0 AND 1.0),
    decay_rate         real NOT NULL DEFAULT 0.02 CHECK (decay_rate >= 0.0),
    access_count       integer NOT NULL DEFAULT 0 CHECK (access_count >= 0),
    last_accessed_at   timestamptz NOT NULL DEFAULT now(),
    compressed_into_id uuid REFERENCES memory.items(id),

    -- Isolation & Sensitivity (enforced via FORCE RLS)
    scope              text NOT NULL DEFAULT 'global', -- global | shared:agents | agent:<name> | project:<slug> | private:user
    sensitivity        text NOT NULL DEFAULT 'normal' CHECK (sensitivity IN (
                           'normal', 'private', 'restricted'
                       )),
    tags               text[] NOT NULL DEFAULT '{}'::text[],

    -- Bitemporal tracking (Valid Time vs Transaction Time)
    valid_from         timestamptz NOT NULL DEFAULT now(),
    valid_to           timestamptz,
    recorded_at        timestamptz NOT NULL DEFAULT now(),
    superseded_by      uuid REFERENCES memory.items(id),
    version            integer NOT NULL DEFAULT 1,
    deleted_at         timestamptz,

    CONSTRAINT chk_valid_time_order CHECK (valid_to IS NULL OR valid_to >= valid_from),
    CONSTRAINT chk_untrusted_no_privileged_promotion CHECK (
        NOT (
            trust = 'untrusted'
            AND status = 'active'
            AND kind IN ('preference', 'procedure', 'autobiographical')
        )
    )
);

CREATE INDEX idx_memory_items_active_scope
    ON memory.items (scope, kind, trust)
    WHERE status = 'active' AND valid_to IS NULL AND deleted_at IS NULL;

CREATE INDEX idx_memory_items_fts
    ON memory.items USING gin (content_tsv)
    WHERE status = 'active' AND valid_to IS NULL AND deleted_at IS NULL;

CREATE INDEX idx_memory_items_trgm
    ON memory.items USING gin (content gin_trgm_ops)
    WHERE status = 'active' AND valid_to IS NULL AND deleted_at IS NULL;

CREATE INDEX idx_memory_items_quarantine
    ON memory.items (recorded_at DESC)
    WHERE status = 'quarantined' AND deleted_at IS NULL;

CREATE INDEX idx_memory_items_tags
    ON memory.items USING gin (tags);

-- -----------------------------------------------------------------------------
-- memory.embeddings: PARTITIONED BY LIST (model_id) so each embedding model
--                    has its own isolated HNSW vector graph (zero-downtime swaps)
-- -----------------------------------------------------------------------------
CREATE TABLE memory.embeddings (
    item_id         uuid NOT NULL REFERENCES memory.items(id) ON DELETE CASCADE,
    model_id        text NOT NULL,
    embedding       halfvec(1024) NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (item_id, model_id)
) PARTITION BY LIST (model_id);

CREATE TABLE memory.embeddings_bge_m3_v1
    PARTITION OF memory.embeddings FOR VALUES IN ('bge-m3@1.0');

CREATE INDEX idx_mem_emb_bge_m3_v1_hnsw
    ON memory.embeddings_bge_m3_v1 USING hnsw (embedding halfvec_cosine_ops)
    WITH (m = 16, ef_construction = 128);

CREATE TABLE memory.embeddings_default
    PARTITION OF memory.embeddings DEFAULT;

-- -----------------------------------------------------------------------------
-- memory.links: Zettelkasten / A-MEM dynamic cross-references & contradictions
-- -----------------------------------------------------------------------------
CREATE TABLE memory.links (
    src_item_id     uuid NOT NULL REFERENCES memory.items(id) ON DELETE CASCADE,
    dst_item_id     uuid NOT NULL REFERENCES memory.items(id) ON DELETE CASCADE,
    relation        text NOT NULL CHECK (relation IN (
                        'supports', 'contradicts', 'supersedes', 'derived_from',
                        'compressed_from', 'related_to', 'caused_by'
                    )),
    weight          real NOT NULL DEFAULT 1.0 CHECK (weight BETWEEN 0.0 AND 1.0),
    created_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (src_item_id, dst_item_id, relation),
    CHECK (src_item_id <> dst_item_id)
);

-- -----------------------------------------------------------------------------
-- FORCE Row-Level Security on memory.items (even table owners obey RLS;
-- runtime connects as non-superuser `nero_runtime` with NOBYPASSRLS)
-- -----------------------------------------------------------------------------
ALTER TABLE memory.items ENABLE ROW LEVEL SECURITY;
ALTER TABLE memory.items FORCE ROW LEVEL SECURITY;

CREATE POLICY memory_scope_isolation ON memory.items
    USING (
        deleted_at IS NULL
        AND (
            current_setting('app.bypass_rls', true) = 'true'
            OR (
                scope = ANY (string_to_array(coalesce(nullif(current_setting('app.allowed_scopes', true), ''), 'global'), ','))
                AND (
                    sensitivity = 'normal'
                    OR current_setting('app.allow_private', true) = 'true'
                )
            )
        )
    )
    WITH CHECK (
        current_setting('app.bypass_rls', true) = 'true'
        OR scope = ANY (string_to_array(coalesce(nullif(current_setting('app.allowed_scopes', true), ''), 'global'), ','))
    );

-- -----------------------------------------------------------------------------
-- Hybrid Search (halfvec HNSW + FTS + pg_trgm merged via RRF + trust/importance)
-- Enables pgvector iterative HNSW scanning to prevent filtered recall collapse
-- -----------------------------------------------------------------------------
CREATE OR REPLACE FUNCTION memory.hybrid_search(
    p_query_text    text,
    p_query_vec     halfvec(1024),
    p_model_id      text DEFAULT 'bge-m3@1.0',
    p_limit         integer DEFAULT 20,
    p_rrf_k         integer DEFAULT 60
)
RETURNS TABLE (
    item_id            uuid,
    kind               text,
    subject            text,
    content            text,
    decision_rationale text,
    trust              text,
    confidence         real,
    importance_score   real,
    source_type        text,
    source_ref         text,
    scope              text,
    rrf_score          double precision
)
LANGUAGE plpgsql
VOLATILE
AS $$
BEGIN
    -- Prevent filtered HNSW recall collapse on pgvector 0.8+
    BEGIN
        PERFORM set_config('hnsw.iterative_scan', 'relaxed_order', true);
    EXCEPTION WHEN undefined_object THEN
        NULL;
    END;

    RETURN QUERY
    WITH vec_hits AS (
        SELECT
            i.id,
            row_number() OVER (ORDER BY e.embedding <=> p_query_vec) AS r_vec
        FROM memory.items i
        JOIN memory.embeddings e
          ON e.item_id = i.id AND e.model_id = p_model_id
        WHERE i.status = 'active'
          AND i.valid_to IS NULL
          AND i.deleted_at IS NULL
        ORDER BY e.embedding <=> p_query_vec
        LIMIT 50
    ),
    fts_hits AS (
        SELECT
            i.id,
            row_number() OVER (
                ORDER BY ts_rank_cd(i.content_tsv, websearch_to_tsquery('simple', p_query_text)) DESC
            ) AS r_fts
        FROM memory.items i
        WHERE i.status = 'active'
          AND i.valid_to IS NULL
          AND i.deleted_at IS NULL
          AND i.content_tsv @@ websearch_to_tsquery('simple', p_query_text)
        LIMIT 50
    ),
    trgm_hits AS (
        SELECT
            i.id,
            row_number() OVER (ORDER BY similarity(i.content, p_query_text) DESC) AS r_trgm
        FROM memory.items i
        WHERE i.status = 'active'
          AND i.valid_to IS NULL
          AND i.deleted_at IS NULL
          AND i.content % p_query_text
        LIMIT 30
    ),
    fused AS (
        SELECT
            coalesce(v.id, f.id, t.id) AS id,
            coalesce(1.0 / (p_rrf_k + v.r_vec), 0.0)
            + coalesce(1.0 / (p_rrf_k + f.r_fts), 0.0)
            + coalesce(0.5 / (p_rrf_k + t.r_trgm), 0.0) AS base_rrf
        FROM vec_hits v
        FULL OUTER JOIN fts_hits f ON f.id = v.id
        FULL OUTER JOIN trgm_hits t ON t.id = coalesce(v.id, f.id)
    )
    SELECT
        i.id,
        i.kind,
        i.subject,
        i.content,
        i.decision_rationale,
        i.trust,
        i.confidence,
        i.importance_score,
        i.source_type,
        i.source_ref,
        i.scope,
        f.base_rrf * (
            CASE i.trust
                WHEN 'user'     THEN 1.25
                WHEN 'verified' THEN 1.15
                WHEN 'internal' THEN 1.00
                ELSE 0.70
            END
        ) * (0.65 + 0.20 * i.confidence + 0.15 * i.importance_score) AS rrf_score
    FROM fused f
    JOIN memory.items i ON i.id = f.id
    ORDER BY rrf_score DESC
    LIMIT p_limit;
END;
$$;

-- -----------------------------------------------------------------------------
-- knowledge: ingested documents, chunks, entities & bitemporal relations
-- -----------------------------------------------------------------------------
CREATE TABLE knowledge.documents (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    uri             text NOT NULL UNIQUE,
    title           text,
    content_sha256  text NOT NULL,
    trust           text NOT NULL DEFAULT 'untrusted' CHECK (trust IN ('user','verified','internal','untrusted')),
    artifact_uri    text,
    metadata        jsonb NOT NULL DEFAULT '{}'::jsonb,
    ingested_at     timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE knowledge.chunks (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    document_id     uuid NOT NULL REFERENCES knowledge.documents(id) ON DELETE CASCADE,
    chunk_index     integer NOT NULL,
    content         text NOT NULL,
    content_tsv     tsvector GENERATED ALWAYS AS (to_tsvector('simple', content)) STORED,
    model_id        text NOT NULL DEFAULT 'bge-m3@1.0',
    embedding       halfvec(1024),
    metadata        jsonb NOT NULL DEFAULT '{}'::jsonb,
    UNIQUE (document_id, chunk_index)
);

CREATE INDEX idx_knowledge_chunks_hnsw
    ON knowledge.chunks USING hnsw (embedding halfvec_cosine_ops)
    WHERE embedding IS NOT NULL;

CREATE INDEX idx_knowledge_chunks_fts
    ON knowledge.chunks USING gin (content_tsv);

CREATE TABLE knowledge.entities (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    entity_type     text NOT NULL,
    canonical_name  text NOT NULL,
    properties      jsonb NOT NULL DEFAULT '{}'::jsonb,
    created_at      timestamptz NOT NULL DEFAULT now(),
    UNIQUE (entity_type, canonical_name)
);

CREATE TABLE knowledge.relations (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    src_entity_id   uuid NOT NULL REFERENCES knowledge.entities(id) ON DELETE CASCADE,
    relation_type   text NOT NULL,
    dst_entity_id   uuid NOT NULL REFERENCES knowledge.entities(id) ON DELETE CASCADE,
    confidence      real NOT NULL DEFAULT 0.8 CHECK (confidence BETWEEN 0.0 AND 1.0),
    source_ref      text NOT NULL,
    valid_from      timestamptz NOT NULL DEFAULT now(),
    valid_to        timestamptz
);

CREATE INDEX idx_knowledge_rel_src ON knowledge.relations (src_entity_id, relation_type) WHERE valid_to IS NULL;
CREATE INDEX idx_knowledge_rel_dst ON knowledge.relations (dst_entity_id, relation_type) WHERE valid_to IS NULL;

COMMIT;
