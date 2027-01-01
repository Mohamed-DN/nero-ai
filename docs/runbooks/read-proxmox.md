# Read Proxmox

NERO asks for the list of nodes, virtual machines and containers. It has no command that changes anything, and the key cannot either.

1. In Proxmox, open **Datacenter → Permissions**:
   - **Users → Add:** user `nero`, realm *Proxmox VE authentication server*.
   - **Permissions → Add → User Permission:** path `/`, user `nero@pve`, role `PVEAuditor`.
   - **API Tokens → Add:** user `nero@pve`, name `read`, *Privilege Separation* off. The secret is shown once.
2. Put the key in a file named `PROXMOX` in the folder set by `NERO_SENTINEL_FILES`, readable only by you, as one line: `nero@pve!read=` followed by the secret.
3. Proxmox signs its own certificate. Open **Node → System → Certificates**, view `pve-root-ca.pem` and save its text as `ca.pem` in the same folder. If that file is already there, add the text at its end.
4. Set these for `nero-apid` and restart it:

   | Variable | Value |
   |---|---|
   | `NERO_SENTINEL_FILES` | The folder of steps 2 and 3, on the computer that runs the containers |
   | `NERO_SENTINEL_CA_FILE` | `/run/nero-sentinel/ca.pem` |
   | `NERO_PVE_URL` | `https://pve.example.com:8006` |

5. Open **Sentinel DBA → Proxmox** and press **Refresh**. The same answer is at `GET /api/v1/sentinel/proxmox/status`.

To stop, delete the token in Proxmox.
