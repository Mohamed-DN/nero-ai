-- =============================================================================
-- NERO AI: work and personal memory kept apart, in PostgreSQL 19 (ADR-0036)
--
-- Each memory and each document belongs to an area: 'work', 'personal' or 'unsorted'.
-- A transaction names the areas it may touch in app.allowed_areas. Without that setting it sees
-- none and writes none, so code that forgets it fails instead of leaking. What was stored before
-- this migration is 'unsorted': visible only with all the memory, until the operator sorts it.
--
-- Apply it together with the nero-apid that knows it: an older one finds no memories and no notes.
--
-- Rollback (the areas already given are lost):
--   BEGIN; DROP POLICY memory_area_isolation ON memory.items;
--   DROP POLICY documents_area_isolation ON knowledge.documents;
--   DROP POLICY chunks_area_isolation ON knowledge.chunks;
--   ALTER TABLE knowledge.documents NO FORCE ROW LEVEL SECURITY, DISABLE ROW LEVEL SECURITY;
--   ALTER TABLE knowledge.chunks NO FORCE ROW LEVEL SECURITY, DISABLE ROW LEVEL SECURITY;
--   ALTER TABLE knowledge.chunks DROP COLUMN area;
--   ALTER TABLE memory.items DROP COLUMN area; ALTER TABLE knowledge.documents DROP COLUMN area;
--   ALTER TABLE tasks.harness_sessions DROP COLUMN memory_area;
--   ALTER TABLE tasks.goal_runs DROP COLUMN memory_area;
--   ALTER TABLE tasks.scheduled_jobs DROP COLUMN memory_area;
--   DROP TABLE memory.choice; DROP FUNCTION memory.area_allowed(text); COMMIT;
-- =============================================================================

BEGIN;

CREATE OR REPLACE FUNCTION memory.area_allowed(area text) RETURNS boolean
LANGUAGE sql STABLE
RETURN area = ANY (string_to_array(coalesce(current_setting('app.allowed_areas', true), ''), ','));

ALTER TABLE memory.items
    ADD COLUMN IF NOT EXISTS area text NOT NULL DEFAULT 'unsorted'
        CHECK (area IN ('work', 'personal', 'unsorted'));

CREATE INDEX IF NOT EXISTS idx_memory_items_area ON memory.items (area, recorded_at DESC);

-- Restrictive: it narrows what memory_scope_isolation allows, it never widens it.
-- memory.embeddings and memory.links follow, because their rules look at memory.items.
DROP POLICY IF EXISTS memory_area_isolation ON memory.items;
CREATE POLICY memory_area_isolation ON memory.items AS RESTRICTIVE
    USING (memory.area_allowed(area))
    WITH CHECK (memory.area_allowed(area));

-- The loaders write the area in the metadata. The column repeats it, so the two cannot differ.
ALTER TABLE knowledge.documents
    ADD COLUMN IF NOT EXISTS area text NOT NULL
        GENERATED ALWAYS AS (coalesce(metadata->>'area', 'unsorted')) STORED
        CHECK (area IN ('work', 'personal', 'unsorted'));

CREATE INDEX IF NOT EXISTS idx_knowledge_documents_area ON knowledge.documents (area);

ALTER TABLE knowledge.documents ENABLE ROW LEVEL SECURITY;
ALTER TABLE knowledge.documents FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS documents_area_isolation ON knowledge.documents;
CREATE POLICY documents_area_isolation ON knowledge.documents
    USING (memory.area_allowed(area))
    WITH CHECK (memory.area_allowed(area));

-- A chunk repeats the area of its document, so that the search filters it before it ranks, and the
-- foreign key keeps the two equal. A transaction that works in one area need not write it.
ALTER TABLE knowledge.documents DROP CONSTRAINT IF EXISTS documents_id_area_key CASCADE;
ALTER TABLE knowledge.documents ADD CONSTRAINT documents_id_area_key UNIQUE (id, area);
ALTER TABLE knowledge.chunks ADD COLUMN IF NOT EXISTS area text;
SET LOCAL app.allowed_areas = 'work,personal,unsorted';
UPDATE knowledge.chunks c SET area = d.area FROM knowledge.documents d WHERE d.id = c.document_id;
ALTER TABLE knowledge.chunks
    ALTER COLUMN area SET NOT NULL,
    ALTER COLUMN area SET DEFAULT current_setting('app.allowed_areas', true),
    ADD CONSTRAINT chunks_document_area_fkey FOREIGN KEY (document_id, area)
        REFERENCES knowledge.documents (id, area) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE knowledge.chunks ENABLE ROW LEVEL SECURITY;
ALTER TABLE knowledge.chunks FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS chunks_area_isolation ON knowledge.chunks;
CREATE POLICY chunks_area_isolation ON knowledge.chunks
    USING (memory.area_allowed(area))
    WITH CHECK (memory.area_allowed(area));

-- A chat, a goal run and a scheduled job keep the choice they started with.
ALTER TABLE tasks.harness_sessions
    ADD COLUMN IF NOT EXISTS memory_area text NOT NULL DEFAULT 'all'
        CHECK (memory_area IN ('all', 'work', 'personal'));
ALTER TABLE tasks.goal_runs
    ADD COLUMN IF NOT EXISTS memory_area text NOT NULL DEFAULT 'all'
        CHECK (memory_area IN ('all', 'work', 'personal'));
ALTER TABLE tasks.scheduled_jobs
    ADD COLUMN IF NOT EXISTS memory_area text NOT NULL DEFAULT 'all'
        CHECK (memory_area IN ('all', 'work', 'personal'));

-- The choice in force, used when a request does not name one.
CREATE TABLE IF NOT EXISTS memory.choice (
    only_row    boolean PRIMARY KEY DEFAULT true CHECK (only_row),
    memory_area text NOT NULL CHECK (memory_area IN ('all', 'work', 'personal')),
    changed_at  timestamptz NOT NULL DEFAULT now()
);

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'nero_runtime') THEN
        GRANT SELECT, INSERT, UPDATE ON memory.choice TO nero_runtime;
        GRANT EXECUTE ON FUNCTION memory.area_allowed(text) TO nero_runtime;
    END IF;
END
$$;

COMMIT;
