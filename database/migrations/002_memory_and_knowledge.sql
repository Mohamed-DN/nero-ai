-- =============================================================================
-- NERO AI — Migration 002: Unified Bitemporal Memory Engine & Knowledge Store
-- Features: Quarantine, Trust Levels, halfvec(1024) versioned embeddings,
--           Row-Level Security (RLS) by scope, SQL Hybrid Search (RRF)
-- =============================================================================

BEGIN;

-- -----------------------------------------------------------------------------
-- memory.items: unified physical store for episodic, semantic, personal,
--               reflective, and draft procedural memories
-- -----------------------------------------------------------------------------
CREATE TABLE memory.items (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    kind            text NOT NULL CHECK (kind IN (
                        'episode', 'fact', 'preference', 'procedure', 'lesson'
                    )),
    subject         text,                           -- primary entity/project/service
    content         text NOT NULL,
    content_tsv     tsvector GENERATED ALWAYS AS (
                        to_tsvector('simple', coalesce(subject, '') || ' ' || content)
                    ) STORED,

    -- Provenance & Anti-Poisoning
    source_type     text NOT NULL CHECK (source_type IN (
                        'conversation', 'tool_result', 'document', 'web', 'reflection', 'manual'
                    )),
    source_ref      text NOT NULL,                  -- message_id, run_id, uri, commit_sha
    trust           text NOT NULL DEFAULT 'untrusted' CHECK (trust IN (
                        'user', 'verified', 'internal', 'untrusted'
                    )),
    status          text NOT NULL DEFAULT 'quarantined' CHECK (status IN (
                        'quarantined', 'active', 'superseded', 'rejected'
                    )),
    confidence      real NOT NULL DEFAULT 0.50 CHECK (confidence BETWEEN 0.0 AND 1.0),

    -- Isolation & Sensitivity (enforced via RLS)
    scope           text NOT NULL DEFAULT 'global', -- global | agent:<name> | project:<slug> | private:user
    sensitivity     text NOT NULL DEFAULT 'normal' CHECK (sensitivity IN (
                        'normal', 'private', 'restricted'
                    )),
    tags            text[] NOT NULL DEFAULT '{}'::text[],

    -- Bitemporal tracking (Valid Time vs Transaction Time)
    valid_from      timestamptz NOT NULL DEFAULT now(),
    valid_to        timestamptz,                    -- NULL means currently valid
    recorded_at     timestamptz NOT NULL DEFAULT now(),
    superseded_by   uuid REFERENCES memory.items(id),
    version         integer NOT NULL DEFAULT 1,

    -- Right to be forgotten (soft delete + scheduled hard purge)
    deleted_at      timestamptz,

    CONSTRAINT chk_valid_time_order CHECK (valid_to IS NULL OR valid_to >= valid_from),
    CONSTRAINT chk_untrusted_not_active_pref CHECK (
        NOT (trust = 'untrusted' AND status = 'active' AND kind IN ('preference', 'procedure'))
    )
);

CREATE INDEX idx_memory_items_active_scope
    ON memory.items (scope, kind, trust)
    WHERE status = 'active' AND valid_to IS NULL AND deleted_at IS NULL;

CREATE INDEX idx_memory_items_fts
    ON memory.items USING gin (content_tsv)
    WHERE status = 'active' AND valid_to IS NULL AND deleted_at IS NULL;

CREATE INDEX idx_memory_items_quarantine
    ON memory.items (recorded_at DESC)
    WHERE status = 'quarantined' AND deleted_at IS NULL;

CREATE INDEX idx_memory_items_tags
    ON memory.items USING gin (tags);

-- -----------------------------------------------------------------------------
-- memory.embeddings: multi-model halfvec(1024) for zero-downtime re-embedding
-- -----------------------------------------------------------------------------
CREATE TABLE memory.embeddings (
    item_id         uuid NOT NULL REFERENCES memory.items(id) ON DELETE CASCADE,
    model_id        text NOT NULL,                  -- e.g. 'bge-m3@1.0'
    embedding       halfvec(1024) NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (item_id, model_id)
);

CREATE INDEX idx_memory_embeddings_hnsw
    ON memory.embeddings USING hnsw (embedding halfvec_cosine_ops)
    WITH (m = 16, ef_construction = 128);

-- -----------------------------------------------------------------------------
-- memory.links: explicit provenance / causal / contradiction links
-- -----------------------------------------------------------------------------
CREATE TABLE memory.links (
    src_item_id     uuid NOT NULL REFERENCES memory.items(id) ON DELETE CASCADE,
    dst_item_id     uuid NOT NULL REFERENCES memory.items(id) ON DELETE CASCADE,
    relation        text NOT NULL CHECK (relation IN (
                        'supports', 'contradicts', 'supersedes', 'derived_from', 'related_to'
                    )),
    created_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (src_item_id, dst_item_id, relation),
    CHECK (src_item_id <> dst_item_id)
);

-- -----------------------------------------------------------------------------
-- Row-Level Security on memory.items
-- Application sets session parameters:
--   SET LOCAL app.allowed_scopes = 'global,agent:nero-ops';
--   SET LOCAL app.allow_private = 'false';
-- -----------------------------------------------------------------------------
ALTER TABLE memory.items ENABLE ROW LEVEL SECURITY;

CREATE POLICY memory_scope_isolation ON memory.items
    USING (
        deleted_at IS NULL
        AND (
            current_setting('app.bypass_rls', true) = 'true'
            OR (
                scope = ANY (string_to_array(coalesce(current_setting('app.allowed_scopes', true), 'global'), ','))
                AND (
                    sensitivity = 'normal'
                    OR current_setting('app.allow_private', true) = 'true'
                )
            )
        )
    );

-- -----------------------------------------------------------------------------
-- Hybrid Search (Vector halfvec + PostgreSQL FTS merged via RRF, k = 60)
-- -----------------------------------------------------------------------------
CREATE OR REPLACE FUNCTION memory.hybrid_search(
    p_query_text    text,
    p_query_vec     halfvec(1024),
    p_model_id      text DEFAULT 'bge-m3@1.0',
    p_limit         integer DEFAULT 20,
    p_rrf_k         integer DEFAULT 60
)
RETURNS TABLE (
    item_id         uuid,
    kind            text,
    subject         text,
    content         text,
    trust           text,
    confidence      real,
    source_type     text,
    source_ref      text,
    scope           text,
    rrf_score       double precision
)
LANGUAGE sql
STABLE
AS $$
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
fused AS (
    SELECT
        coalesce(v.id, f.id) AS id,
        coalesce(1.0 / (p_rrf_k + v.r_vec), 0.0)
        + coalesce(1.0 / (p_rrf_k + f.r_fts), 0.0) AS base_rrf
    FROM vec_hits v
    FULL OUTER JOIN fts_hits f ON f.id = v.id
)
SELECT
    i.id,
    i.kind,
    i.subject,
    i.content,
    i.trust,
    i.confidence,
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
    ) * (0.75 + 0.25 * i.confidence) AS rrf_score
FROM fused f
JOIN memory.items i ON i.id = f.id
ORDER BY rrf_score DESC
LIMIT p_limit;
$$;

-- -----------------------------------------------------------------------------
-- knowledge: ingested documents, chunks, and relational knowledge graph
-- (Upgrade to Apache AGE only when promotion trigger in ADR-0009 is met)
-- -----------------------------------------------------------------------------
CREATE TABLE knowledge.documents (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    uri             text NOT NULL UNIQUE,
    title           text,
    content_sha256  text NOT NULL,
    trust           text NOT NULL DEFAULT 'untrusted' CHECK (trust IN ('user','verified','internal','untrusted')),
    artifact_uri    text,                           -- pointer to raw PDF/HTML in Artefact Store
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
    entity_type     text NOT NULL,                  -- project | service | person | concept | database | host
    canonical_name  text NOT NULL,
    properties      jsonb NOT NULL DEFAULT '{}'::jsonb,
    created_at      timestamptz NOT NULL DEFAULT now(),
    UNIQUE (entity_type, canonical_name)
);

CREATE TABLE knowledge.relations (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    src_entity_id   uuid NOT NULL REFERENCES knowledge.entities(id) ON DELETE CASCADE,
    relation_type   text NOT NULL,                  -- depends_on | runs_on | authored_by | monitors
    dst_entity_id   uuid NOT NULL REFERENCES knowledge.entities(id) ON DELETE CASCADE,
    confidence      real NOT NULL DEFAULT 0.8 CHECK (confidence BETWEEN 0.0 AND 1.0),
    source_ref      text NOT NULL,
    valid_from      timestamptz NOT NULL DEFAULT now(),
    valid_to        timestamptz
);

CREATE INDEX idx_knowledge_rel_src ON knowledge.relations (src_entity_id, relation_type) WHERE valid_to IS NULL;
CREATE INDEX idx_knowledge_rel_dst ON knowledge.relations (dst_entity_id, relation_type) WHERE valid_to IS NULL;

COMMIT;
