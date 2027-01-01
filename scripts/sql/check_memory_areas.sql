-- Checks as nero_runtime that work and personal memory cannot be read or written from the other
-- side (ADR-0036). Everything it writes is rolled back. Run it on a database with all migrations.

BEGIN;
SET LOCAL app.allowed_scopes = 'global';
SET LOCAL app.allowed_areas = 'work,personal,unsorted';

INSERT INTO memory.items (kind, subject, content, source_type, source_ref, trust, status, area)
SELECT 'fact', 'area-check', 'The renewal meeting is on ' || day, 'manual', 'check', 'verified', 'active', area
FROM (VALUES ('Tuesday', 'work'), ('Thursday', 'personal'), ('Friday', 'unsorted')) AS v (day, area);

INSERT INTO memory.embeddings (item_id, model_id, embedding)
SELECT id, 'bge-m3@1.0', array_fill(0.02::real, ARRAY[1024])::halfvec(1024)
FROM memory.items WHERE subject = 'area-check';

INSERT INTO memory.links (src_item_id, dst_item_id, relation)
SELECT a.id, b.id, 'related_to'
FROM memory.items a JOIN memory.items b ON a.area = 'work' AND b.area = 'personal'
WHERE a.subject = 'area-check' AND b.subject = 'area-check';

WITH d AS (
    INSERT INTO knowledge.documents (uri, title, content_sha256, trust, metadata)
    SELECT 'check:' || area, 'Renewal', repeat('0', 64), 'verified', jsonb_build_object('area', area)
    FROM unnest(ARRAY['work', 'personal', 'unsorted']) AS area
    RETURNING id, area
)
INSERT INTO knowledge.chunks (document_id, chunk_index, content, area)
SELECT id, 0, 'Renewal', area FROM d;

INSERT INTO knowledge.links (from_id, area, target, to_id)
SELECT id, area, 'itself', id FROM knowledge.documents WHERE uri LIKE 'check:%';
INSERT INTO knowledge.script_runs (source, area, database_name, changed, statements)
SELECT 'check', area, 'check', false, 1 FROM unnest(ARRAY['work', 'personal']) AS area;

DO $$
DECLARE
    mine text;
    seen text;
    n int;
    refused boolean;
BEGIN
    FOREACH mine IN ARRAY ARRAY['work', 'personal'] LOOP
        PERFORM set_config('app.allowed_areas', mine, true);

        SELECT string_agg(DISTINCT area, ',') INTO seen FROM memory.items;
        IF seen IS DISTINCT FROM mine THEN RAISE EXCEPTION 'items: % sees %', mine, seen; END IF;
        SELECT string_agg(DISTINCT area, ',') INTO seen FROM knowledge.documents;
        IF seen IS DISTINCT FROM mine THEN RAISE EXCEPTION 'documents: % sees %', mine, seen; END IF;
        SELECT count(*) INTO n FROM knowledge.chunks WHERE content = 'Renewal';
        IF n <> 1 THEN RAISE EXCEPTION 'chunks: % sees %', mine, n; END IF;
        SELECT string_agg(DISTINCT area, ',') INTO seen FROM knowledge.links;
        IF seen IS DISTINCT FROM mine THEN RAISE EXCEPTION 'document links: % sees %', mine, seen; END IF;
        SELECT string_agg(DISTINCT area, ',') INTO seen FROM knowledge.script_runs;
        IF seen IS DISTINCT FROM mine THEN RAISE EXCEPTION 'runs: % sees %', mine, seen; END IF;
        SELECT count(*) INTO n FROM memory.links;
        IF n <> 0 THEN RAISE EXCEPTION 'links: % sees %', mine, n; END IF;
        SELECT count(*) INTO n
        FROM memory.hybrid_search('renewal meeting', array_fill(0.02::real, ARRAY[1024])::halfvec(1024))
        WHERE subject = 'area-check';
        IF n <> 1 THEN RAISE EXCEPTION 'search: % finds %', mine, n; END IF;

        -- Neither a new row nor an own one may end in the other area.
        FOREACH seen IN ARRAY ARRAY[
            'INSERT INTO memory.items (kind, content, source_type, source_ref, area) VALUES (''fact'', ''x'', ''manual'', ''check'', ''unsorted'')',
            'UPDATE memory.items SET area = ''unsorted''',
            'UPDATE knowledge.documents SET metadata = ''{"area": "unsorted"}''',
            'UPDATE knowledge.chunks SET area = ''unsorted'''
        ] LOOP
            refused := false;
            BEGIN
                EXECUTE seen;
            EXCEPTION WHEN insufficient_privilege THEN
                refused := true;
            END;
            IF NOT refused THEN RAISE EXCEPTION '% may run: %', mine, seen; END IF;
        END LOOP;
    END LOOP;

    -- The area of a document takes its chunks with it, and a chunk cannot differ from its document.
    PERFORM set_config('app.allowed_areas', 'work,personal,unsorted', true);
    UPDATE knowledge.documents SET metadata = '{"area": "work"}' WHERE uri = 'check:unsorted';
    SELECT count(*) INTO n FROM knowledge.chunks WHERE area = 'work' AND content = 'Renewal';
    IF n <> 2 THEN RAISE EXCEPTION 'a chunk stayed behind its document'; END IF;
    refused := false;
    BEGIN
        UPDATE knowledge.chunks SET area = 'personal' WHERE content = 'Renewal';
        SET CONSTRAINTS ALL IMMEDIATE;
    EXCEPTION WHEN foreign_key_violation THEN
        refused := true;
    END;
    IF NOT refused THEN RAISE EXCEPTION 'a chunk left its document'; END IF;

    -- A link cannot join a work document to a personal one.
    refused := false;
    BEGIN
        INSERT INTO knowledge.links (from_id, area, target, to_id)
        SELECT a.id, a.area, 'across', b.id FROM knowledge.documents a, knowledge.documents b
        WHERE a.uri = 'check:work' AND b.uri = 'check:personal';
    EXCEPTION WHEN foreign_key_violation THEN
        refused := true;
    END;
    IF NOT refused THEN RAISE EXCEPTION 'a link joins two areas'; END IF;

    -- Code that forgets to name the areas gets nothing.
    PERFORM set_config('app.allowed_areas', '', true);
    SELECT (SELECT count(*) FROM memory.items) + (SELECT count(*) FROM knowledge.documents)
         + (SELECT count(*) FROM knowledge.chunks) + (SELECT count(*) FROM knowledge.links)
         + (SELECT count(*) FROM knowledge.script_runs) INTO n;
    IF n <> 0 THEN RAISE EXCEPTION 'no area named, and % rows are visible', n; END IF;
END
$$;
ROLLBACK;
