# Add scripts and procedures

NERO can search your own `.sql`, `.md` and `.txt` files and name them in its answers. It never runs them and never changes them.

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
| `POST /api/v1/library/refresh` | Read the folders now (admin) |

Search by meaning needs `NERO_LLM_EMBED_MODEL` with 1024 dimensions. Files over 512 KB, hidden files and links are skipped.
