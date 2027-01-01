# Database not answering
engine: any
codes: unreachable, PG_PANIC, PG_FATAL, TNS-12541, TNS-12514, ORA-12541, ORA-12514, ORA-01034, ORA-01033
source: https://www.postgresql.org/docs/current/server-start.html
source: https://docs.oracle.com/en/error-help/db/ora-12541/
---
## Meaning
Sentinel could not connect. The server, the network between, the certificate or the account can be the cause. In a PostgreSQL log, `FATAL` ends one session and `PANIC` ends the server.

## Check
1. What the last reading says: a refused connection means the service is down, a silent one means the machine or a firewall, a refused sign-in means the account.
2. Whether other targets on the same machine or network answer.
3. On the server: is the service running, is the disk full, did the system stop it for lack of memory?
4. The last lines of the database log before the stop.

## Fix
- Solve the cause in the log before starting it again. After a full disk, free space first.
- PostgreSQL recovers by itself at the start. Let it finish, and never delete `postmaster.pid` while a process is alive.
- Oracle: start the listener if only it is down. `ORA-01033` means the instance is starting or stopping.
- The password or the certificate expired: renew it under the same name on the server of NERO.

## False alarm
A planned restart, or one failed check between two good ones. `FATAL` for a wrong password is a failed sign-in, not a fault of the database.
