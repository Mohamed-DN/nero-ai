-- =============================================================================
-- NERO AI: links between documents and the runs of scripts, in PostgreSQL 19 (ADR-0037)
--
-- A link belongs to the area of its document, and both ends are in that area: no link can show
-- in work memory that a personal note exists, or the other way round.
-- Links are read from the texts of knowledge.documents and can be filled again at any time.
--
-- Rollback (the list of past runs is lost):
--   BEGIN; DROP TABLE knowledge.links; DROP TABLE knowledge.script_runs;
--   UPDATE knowledge.documents SET metadata = metadata - 'linked'; COMMIT;
-- =============================================================================

BEGIN;

CREATE TABLE IF NOT EXISTS knowledge.links (
    from_id  uuid NOT NULL,
    area     text NOT NULL,
    -- As the text names it, so that a file that arrives later can still be found.
    target   text NOT NULL CHECK (length(target) BETWEEN 1 AND 500),
    to_id    uuid,
    PRIMARY KEY (from_id, target),
    CONSTRAINT links_from_fkey FOREIGN KEY (from_id, area)
        REFERENCES knowledge.documents (id, area) ON UPDATE CASCADE ON DELETE CASCADE,
    CONSTRAINT links_to_fkey FOREIGN KEY (to_id, area)
        REFERENCES knowledge.documents (id, area) ON UPDATE CASCADE ON DELETE SET NULL (to_id)
);

CREATE INDEX IF NOT EXISTS idx_knowledge_links_to ON knowledge.links (to_id) WHERE to_id IS NOT NULL;

ALTER TABLE knowledge.links ENABLE ROW LEVEL SECURITY;
ALTER TABLE knowledge.links FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS links_area_isolation ON knowledge.links;
CREATE POLICY links_area_isolation ON knowledge.links
    USING (memory.area_allowed(area))
    WITH CHECK (memory.area_allowed(area));

-- Without the values that were filled in and without the answers, which can hold private data.
CREATE TABLE IF NOT EXISTS knowledge.script_runs (
    id             uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    source         text NOT NULL,
    area           text NOT NULL CHECK (area IN ('work', 'personal', 'unsorted')),
    database_name  text NOT NULL,
    changed        boolean NOT NULL,
    statements     integer NOT NULL CHECK (statements >= 0),
    error          text,
    ran_at         timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_knowledge_script_runs_source
    ON knowledge.script_runs (source, ran_at DESC);

ALTER TABLE knowledge.script_runs ENABLE ROW LEVEL SECURITY;
ALTER TABLE knowledge.script_runs FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS script_runs_area_isolation ON knowledge.script_runs;
CREATE POLICY script_runs_area_isolation ON knowledge.script_runs
    USING (memory.area_allowed(area))
    WITH CHECK (memory.area_allowed(area));

-- Repair notes stored before migration 013 had no area, and work could no longer replace them.
SET LOCAL app.allowed_areas = 'work,personal,unsorted';
UPDATE knowledge.documents SET metadata = metadata || '{"area": "work"}'
WHERE uri LIKE 'note:%' AND area = 'unsorted';

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'nero_runtime') THEN
        GRANT SELECT, INSERT, UPDATE, DELETE ON knowledge.links TO nero_runtime;
        GRANT SELECT, INSERT ON knowledge.script_runs TO nero_runtime;
    END IF;
END
$$;

COMMIT;
