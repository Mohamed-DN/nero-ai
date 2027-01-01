# Diagnose an alert

If the database already exists, apply migration `011_sentinel_diagnosis_and_approvals.sql` before the new `nero-apid`.

## Models
- The diagnosis uses the `general` profile (`NERO_LLM_GENERAL_MODEL`).
- Search by meaning uses `NERO_LLM_EMBED_MODEL`, which must give 1024 dimensions. Notes are indexed after each round of checks.

Both are optional.

## Read a diagnosis
1. Open **Sentinel DBA → Alerts** and press **Diagnose**.
2. **Real problem** and **Over** come from the repeated check. **Probably a false alarm** and **Unclear** are judgements: open **Facts** and look at the ones in bold.
3. Statements marked *written by the model, not tried* need more care than those copied from a note.
4. Run a statement yourself, with your own tool and account. Sentinel never does.

## Add a note
Open **Sentinel DBA → Repair notes → Add note**. Write the error codes, such as `ORA-00060`, or the code of the alert, such as `storage`: a note with the right code is always used first. A note can hold what is normal in your systems, for example a job that prints an error on purpose.

## Answer a request from chat
Chat can read databases and alerts. For a change it files a request, shown above the chat and in Sentinel. **Approve** needs the admin token. Read the request twice when it says that the chat had read text from outside.

| Endpoint | Use |
|---|---|
| `POST /api/v1/sentinel/alerts/{id}/diagnose?lang=en` | Diagnose, `lang` is `en` or `it` (admin) |
| `GET /api/v1/sentinel/alerts/{id}/diagnoses` | Earlier diagnoses, newest first |
| `GET /api/v1/sentinel/notes?q=…&engine=…` | Search the notes |
| `PUT /api/v1/sentinel/notes` | Add or replace a note of yours (admin) |
| `DELETE /api/v1/sentinel/notes/{name}` | Remove a note of yours (admin) |
| `GET /api/v1/approvals` | Requests and their outcome |
| `POST /api/v1/approvals/{id}/approve`, `…/reject` | Answer one (admin) |
