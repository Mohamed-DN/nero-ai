# Read Checkmk or Enterprise Manager

If the database already exists, apply migration `010_sentinel_monitors.sql` before the new `nero-apid`.

## Checkmk
- **REST API:** create an automation user with a role that can only see hosts and services. Address: `https://host/site`.
- **Livestatus:** enable *Access to Livestatus via TCP* with encryption and allow the address of this server. Address: `livestatus://host/site`, port 6557 unless given. No account is needed.
- **Agent without a server:** allow this server in `only_from`. Address: `agent://host`, port 6556 unless given.

## Enterprise Manager
Create an administrator with the *View* privilege on the targets to read and no other. Address: `https://host:port`, the port of the console.

## Register it
1. Give the secret to `nero-apid` as in step 2 of [Register a database](register-a-database.md).
2. For a private certificate authority, add it to `NERO_SENTINEL_CA_FILE`. A Checkmk site has its own in `etc/ssl/ca.pem`.
3. Open **Sentinel DBA → Other monitoring systems**, or call the API:

   ```bash
   curl -X POST http://127.0.0.1:8000/api/v1/sentinel/monitors \
     -H "Content-Type: application/json" -H "X-Nero-Admin-Token: $NERO_ADMIN_TOKEN" \
     -d '{"name":"office","kind":"checkmk","address":"https://monitoring.example.com/prod",
          "username":"nero","credential_ref":"CHECKMK"}'
   ```

   `kind` is `checkmk` or `enterprise_manager`.
4. Press **Check**. After that it is read at every round of checks.

| Endpoint | Use |
|---|---|
| `GET /api/v1/sentinel/monitors` | Systems and their current problems |
| `POST /api/v1/sentinel/monitors` | Add or replace one (admin) |
| `POST /api/v1/sentinel/monitors/{name}/check` | Read now (admin) |
| `GET /api/v1/sentinel/monitors/{name}/metrics?target=…&group=…` | Latest values of an Enterprise Manager metric group (admin) |
| `DELETE /api/v1/sentinel/monitors/{name}` | Remove it and its alerts (admin) |
