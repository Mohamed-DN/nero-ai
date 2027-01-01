# ADR-0035: A Library of the Operator's Scripts and Procedures

- **Status:** Accepted
- **Date:** 2027-01-01
- **Builds on:** [ADR-0034](0034-sentinel-diagnosis-notes-and-approvals.md)

## Context
An experienced administrator has hundreds of scripts and written procedures. They are worth more than what a model remembers, if the right one is found at the right moment. They also may hold things that do not belong in a public repository.

## Decision
1. **The files stay where they are.** The server reads folders named in `NERO_LIBRARY`. This repository holds the reader, never the texts. A file that changes is read again, one that is deleted is forgotten. A folder that cannot be read, or is suddenly empty, changes nothing.
2. **PostgreSQL holds text and vectors and answers every search.** Two rankings are joined by reciprocal rank fusion: meaning with weight 1, words with 0.25. With equal weights, common words pushed answers down. Without an embedding model, titles take the place of meaning. With `bge-m3`, a question whose best similarity is under 0.47 is answered with "nothing is close".
3. **Qdrant gets a copy** in the collection `nero_library`, for looking at the whole and for other programs. Nothing here reads it back, so it can be deleted and made again.
4. **Files are cut where their author cut them.** A procedure is cut at its headings, at most 2,400 characters, and a section under 500 joins the next. A script stays whole up to 6,000 characters; a longer one is cut at its procedures and functions, then at blank lines, at most 3,000. In front of each part stand the file name and its headings, and for later parts of a script its first comment. Each part keeps its line numbers, so an answer can name its source.
5. **Each script carries a judgement made by rules:** whether every statement only reads, and whether it uses views of the paid Oracle Diagnostics or Tuning Pack. What is not understood counts as able to change a database.
6. **Scripts are found, shown and cited, never run.** In chat, `scripts_search` and `script_read` return text that taints the conversation, like any text from outside.
7. **Written passwords are replaced by `***`** before anything is stored, and files with a private key are skipped. This is a second net, not a reason to keep passwords in scripts.
8. **Each folder says its area,** `work` or `personal`, with no default, and the operator's choice of memory ([ADR-0036](0036-work-and-personal-memory.md)) applies to it. Chat about databases and diagnosis search only `work`.

## Measured
55 questions on 477 documents, one answer each, first 8,000 characters read. The sample is small and the weights were chosen on the same questions, so they are a start.

| Cut | Answers found |
|---|---:|
| Fixed, 1,000 characters | 44 |
| Headings and statements, 1,800 | 47 |
| As in point 4 | 49 |

## Alternatives
- **Qdrant as the only store:** words, filters and deletions would need a second system beside it, and two stores can disagree.
- **Loading the scripts into this repository:** they are personal, large, and partly written by others under other licences.
- **Cutting every so many characters:** simpler, but it parts a statement from its `WHERE` and a step from its warning.

## Consequences
- The first reading of a large folder takes time for the vectors. Words and titles work from the start.
- A script that calls another file, or has PL/SQL, is marked as able to change a database even when it does not.
- The limit of 0.47 was measured with `bge-m3` only and its margin is thin. Other models give no such warning.
- A password written in an unusual way is not recognised.
- **Rollback:** deploy the previous version, then `DELETE FROM knowledge.documents WHERE uri LIKE 'library:%'` and delete the Qdrant collection `nero_library`. No migration is needed.
