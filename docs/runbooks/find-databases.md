# Find Databases on Your Network

1. List the addresses NERO may search, only ones you administer, and restart `nero-apid`.

   ```bash
   NERO_SENTINEL_DISCOVERY_ALLOW="192.0.2.0/28, 198.51.100.7"
   NERO_SENTINEL_DISCOVERY_PORTS="5432,5433,1521,6379"   # optional; default 5432, 1521, 6379
   ```

2. Open **Sentinel DBA → Find databases** and press **Search**. **Add** fills in the registration form.

A server marked **No password required** accepts commands from anyone who reaches it. Close it first.

## Also ask the machines over SSH (optional)

This finds databases on other ports, and those that answer only on their own machine.

1. Create a key and a user without other rights on each Linux machine. In its `~/.ssh/authorized_keys`, limit the key to the one command NERO sends:

   ```text
   restrict,command="cat /proc/net/tcp /proc/net/tcp6" ssh-ed25519 AAAA... nero
   ```

2. Write the host keys to a file. Compare each fingerprint with the one shown on the machine itself (`ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub`) before you trust it.

   ```bash
   ssh-keyscan -t ed25519 198.51.100.7 > nero_known_hosts
   ssh-keygen -lf nero_known_hosts
   ```

3. Set `NERO_SENTINEL_SSH_USER`, `NERO_SENTINEL_SSH_KEY_FILE` and `NERO_SENTINEL_SSH_KNOWN_HOSTS`. The key must be readable only by the service account.

| Endpoint | Use |
|---|---|
| `GET /api/v1/sentinel/discovery` | Scope and last result |
| `POST /api/v1/sentinel/discovery` | Search now (admin) |
