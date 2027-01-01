# Add scripts and procedures

NERO can search your own `.sql`, `.md` and `.txt` files and name them in its answers. It never changes the files. Scripts run as described below.

1. Make the folder visible to the container, read only. In `infrastructure/podman/podman-compose.yml` the folder in `NERO_LIBRARY_DIR` appears as `/library`.
2. Set the folders, separated by commas, and start `nero-apid` again:

   ```bash
   NERO_LIBRARY_DIR=/path/on/this/computer
   NERO_LIBRARY=oracle:work=/library/oracle-lab,postgresql:work=/library/pg-scripts
   ```

   Each folder says what it is for: `work`, or `personal` for private things. Chat and diagnosis about databases search only `work`.
3. Open **Sentinel DBA → Scripts and procedures**. It shows how many files were read and how far the search by meaning is.

Folders are read again every hour. **Read again** does it now.

| Endpoint | Use |
|---|---|
| `GET /api/v1/library` | Folders, files and progress |
| `GET /api/v1/library/search?q=…&engine=oracle&area=work` | Search |
| `GET /api/v1/knowledge` | Documents and links that the memory in use may show |
| `GET /api/v1/knowledge/document?source=…` | One document with its links and values to fill in |
| `POST /api/v1/knowledge/run` | Run a script, or ask for approval (admin) |
| `POST /api/v1/library/refresh` | Read the folders now (admin) |

Search by meaning needs `NERO_LLM_EMBED_MODEL` with 1024 dimensions. Files over 512 KB, hidden files and links are skipped.

## Link documents

Write `[[note]]` or a Markdown link to the file in a note, `-- Runbook: note.md` in a script. The **Knowledge** page shows the folders, each document with its links, and the cloud.

## Run a script

Open it on the **Knowledge** page, choose the database, fill in the values and press **Run**. This works for scripts that only read.

A script that changes something needs an account of its own on that database:

1. Create the account in the database with only the rights that your scripts need.
2. Put its password in a server secret, as for the reading account.
3. In **Sentinel DBA → Add database**, register the database again with **User for changes** and **Secret for changes**.

**Request approval** then shows the exact statements. They run when you press **Approve**. If one fails, the rest does not run. What was already committed stays.
