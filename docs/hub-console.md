# Nero AI + Nero Hub

This optional, single-operator companion serves the working tree's chat UI on IPv4 loopback. The personal launcher on port 8786 also works when the API on port 8000 is stopped. Use the local Hub installation and database for this user. The companion needs Python 3.11 or newer and the Nero Hub native binary. It does not install a scheduled task or change the packaged API.

## Start all services

Open the personal launcher and press the power button in the header. A second click while startup is running opens the same progress panel. When visiting port 8000 directly, authorize the tab once by selecting the personal launcher file. If both services are down, run the Windows shortcut or start-hub.ps1 first.

The authenticated local companion can resume installed NERO containers from a fixed list. It never accepts a shell command or container name from the browser. The Windows launcher also starts installed Basalt, Ollama and Voice components and their local tunnels. Existing containers, old API backups and unrelated workloads are preserved. Missing core services require the original installation procedure. Running indicates process and listening-port checks, with HTTP checks for the API and native model services. It does not imply that a model has completed inference.

## Open

On Windows run `./scripts/start-hub.ps1`. Its defaults assume the Hub checkout is a sibling directory named `agent-hub`. Use `-Hub` to choose another checkout. The database is selected in order of precedence by `-Database`, `NERO_HUB_DB`, then `.nero-hub/hub.db` in the user's folder. Only when no override is set and the default file is absent does the launcher look for the older `.remoloc-agent-hub/hub.db`. A missing override stops startup. No database is created or copied. Pass `-NoBrowser` for unattended startup. The launcher checks the owner of the listening process before reuse.

On other systems run `python3 -I scripts/hub_console.py --hub /path/to/agent-hub --db /path/to/hub.db`. Stop the foreground server with Ctrl+C. The Windows desktop bridge is optional.

Open the generated **Open Nero AI.html** in the user's private `.nero-console` folder. This file is a bearer credential. Keep it private. Each start replaces the key and invalidates previous tabs. The browser removes the fragment from the address bar and keeps the key in session storage. Close the tab to end that browser session. Keep the service on loopback. Do not expose it through a network proxy. The service forwards only local API calls to port 8000. It accepts no remote backend setting. Never enter secrets in Hub messages. They are stored by the Hub, and the native client receives them as process arguments.

## Group work

The personal launcher opens the updated Nero AI interface on 127.0.0.1 port 8786. In an existing tab open **Agents** and select the launcher file locally. Only the authenticated /hub endpoint on port 8786 allows this exact browser origin. The local companion must stay running.

In standard chat, type `/team Review the migration`, `/orchestra Compare options` or `/master Review the tradeoffs`. Select two to six mailboxes and confirm. Only the single-line task goes into the role instructions. The full message must fit the native 240-character limit. Team requests independent results. Orchestra asks the chosen coordinator to collect replies. Master arranges peer review in a ring. All use one shared ticket. The receiving agents must read mail and follow the instructions. There is no automatic voting or guaranteed execution.

The interaction chart groups the latest 50 local exchanges by direction and counts acknowledgements. Other agents' message bodies stay private. The view refreshes every 15 seconds while visible. The Hub database also stores reservation digests and receipts in `console_runs`. An interrupted submission stays reserved. Check the mailbox and resend only missing messages directly.

## Direct an agent

1. Open a standard chat, select **Hub**, then choose the agent and destination. The editor starts empty. **Use draft** copies the standard draft only on request. The Hub accepts one printable line of up to 240 characters.
2. **Inbox** creates a message for the agent to read. **Session** sends a request addressed to a current idle handle. **Status only** covers inactive, unbound, linked-only and stale records. The selector displays the latest registered handle for each project and actor, up to 100. It cannot browse arbitrary provider histories.
3. **Resume app** uses a pinned project in the local desktop bridge profile. The operator must authorize the dedicated sender `nero-ai` in the local sender list. Use the same database as the desktop sidecar. The listener checks the actual app, quota and locks. An unavailable listener can leave a request queued.
4. **Resume CLI** appears for a current idle session with a saved binding in the local runner profile or a confirmed delivery, and `nero-ai` among its authorized helpers. The existing Hub runner validates availability, exact session binding, quota, workspace, locks and the answer marker. This path supports read-only reviews. No fresh session is substituted. To reuse an older conversation its owner must register the exact binding locally and refresh idle presence.
5. **Refresh** reads the latest 60 messages addressed to or sent by Nero AI. Acknowledgement means receipt. Completion requires an actual reply and evidence. Runner replies are kept in process memory until restart. Check the inbox before retrying uncertain results.

## Private chat

**Hidden** uses `secret_readonly`. **Detached** uses `detached`. Both require inference. They send the current private thread to the model with tools disabled. The two browser buffers are separate. Clear chat aborts the matching browser request and discards that local history. It cannot recall data already sent to a provider. Neither mode provides the Hub composer.

## Verification

Run `python tests/test_console_ui.py` and `python tests/test_hub_console.py`. Set `TEST_HUB_BINARY` to an absolute path to the native binary to include the Chromium and temporary SQLite integration case. This uses synthetic identities and a fixture for CLI execution. No external agent is contacted. The separate `tests/test_console_restart.py` requires `NERO_CONSOLE_TEST_IMAGE` pointing at a matching local build.

To roll back, stop the companion process, remove its personal launcher, and return to the original API console. Remove the dedicated sender from the private bridge configuration if it is no longer used. Existing Hub receipts remain in the database.
