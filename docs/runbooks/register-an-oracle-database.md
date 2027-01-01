# Register an Oracle Database in Sentinel

## 1. Create the account
For one pluggable database, connect to it as an administrator:

```sql
CREATE USER nero_monitor IDENTIFIED BY "choose-a-password";
GRANT CREATE SESSION, SELECT_CATALOG_ROLE TO nero_monitor;
```

For the whole container database, connect to the root. Without the last line the account sees only the root, and the check says so:

```sql
CREATE USER c##nero_monitor IDENTIFIED BY "choose-a-password" CONTAINER = ALL;
GRANT CREATE SESSION, SELECT_CATALOG_ROLE TO c##nero_monitor CONTAINER = ALL;
ALTER USER c##nero_monitor SET CONTAINER_DATA = ALL CONTAINER = CURRENT;
```

## 2. Register it
Follow [Register a database](register-a-database.md) from step 2, with `"engine": "oracle"`, the listener port, and the **service name** in `database`. A SID is not accepted.

## 3. TLS
Set `"tls": "require"` and the TCPS port of the listener. For a private authority, `NERO_SENTINEL_CA_FILE` must point to a PEM file named `ewallet.pem`. The name in the certificate must match `host`.

## What a message means

| Message | Do this |
|---|---|
| `ORA-01017` | Check the user name and the secret |
| `ORA-12514` | The service name is wrong, or the database is not registered with the listener |
| `the account needs the SELECT_CATALOG_ROLE role` | Repeat step 1 |
| `only the root is visible` | Run the `ALTER USER` of step 1 |
| `no answer within 20 seconds` | The server accepts connections but does not answer |
| `nero-oracle-collector cannot start` | Install it next to `nero-apid`, or set `NERO_SENTINEL_ORACLE_COLLECTOR` |

Nothing here reads AWR, ASH or another view of the Diagnostics and Tuning Packs.
