# Register a Database in Sentinel

For Oracle, prepare the account as in [Register an Oracle database](register-an-oracle-database.md), then start here from step 2.

1. Create a monitoring account on the PostgreSQL server. `pg_monitor` is enough; do not use a superuser.

   ```sql
   CREATE ROLE nero_monitor LOGIN CONNECTION LIMIT 3 IN ROLE pg_monitor;
   \password nero_monitor
   ```

2. Give the password to `nero-apid` under a name of your choice, here `ORDERS_DB`. Use one of:
   - the environment variable `NERO_SENTINEL_SECRET_ORDERS_DB`;
   - a file named `ORDERS_DB`, readable only by the service account, in the directory set by `NERO_SENTINEL_SECRETS_DIR`. With the Compose file, put it in the folder set by `NERO_SENTINEL_FILES`.

   Files are read at each check. A new environment variable needs a restart.

3. If a private authority signed the server certificate, set `NERO_SENTINEL_CA_FILE` to its PEM file.

4. Open **Sentinel DBA → Add database** in the console, or call the API:

   ```bash
   curl -X POST http://127.0.0.1:8000/api/v1/sentinel/targets \
     -H "Content-Type: application/json" -H "X-Nero-Admin-Token: $NERO_ADMIN_TOKEN" \
     -d '{"name":"orders","engine":"postgresql","host":"orders.example.com","port":5432,
          "environment":"production","database":"orders","username":"nero_monitor",
          "credential_ref":"ORDERS_DB","owner_contact":"DBA on call"}'
   ```

5. Press **Check**. A reading with `problems` explains what could not be measured.

| Endpoint | Use |
|---|---|
| `POST /api/v1/sentinel/targets` | Add or replace a target (admin) |
| `POST /api/v1/sentinel/targets/{name}/check` | Check now (admin) |
| `GET /api/v1/sentinel/targets/{name}/history` | Last readings |
| `DELETE /api/v1/sentinel/targets/{name}` | Remove a target, its history and its alerts (admin) |
