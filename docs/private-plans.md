# Protected advice in NERO AI

Open **Agents → Protected** or type `/privato` alone in the standard chat. For sensitive data use the file picker inside the check panel. Do not paste the data in the chat, in instructions or in the mailbox.

| Choice | What leaves the panel | When to use it |
| --- | --- | --- |
| Local | No file content and no request. The page keeps reading the state and the local Hub mailbox. | You already know which check you want. |
| Protected | A generic predefined goal, recipient, sender, time and request identifiers. The Hub records the request and the reply. | You want a suggestion from a registered agent. |
| Free text | The whole text, roles and members. The direct message window uses free text too. | Public work or a synthetic example. The receiving apps may use outside services. |

## An example

1. Choose a mailbox and a goal. Open **Message preview** to read the exact text, then send the request with **Ask the agent**. The receipt shows that it is queued. Somebody must be reading the mailbox: to connect one, see the [Hub guide](hub-console.md).
2. The agent replies to `nero-ai` on the same ticket with exactly one code among `CHECK missing`, `CHECK duplicates` and `CHECK numbers`. Refresh the Agents page. **Select check** appears when request and reply are among the latest 60 messages and the sender matches. Free text stays readable. No reply runs code.
3. **Select check** opens an empty panel and forgets the previous file. You can also open **Local** directly and choose the check by hand. Choose the file and press **Run check**. The result stays in the panel; **Clear** removes it. Leaving the page, changing language or moving to free text clears the panel. This does not delete the original file and does not guarantee that the memory of the computer is wiped.

Try it with a JSON file that contains `[{"value":2,"group":"A"},{"value":4}]`. Expected results of the three checks: one missing field, no duplicates, mean 3 over two values.

- Missing fields are keys absent from a record but present in others, null, and empty or blank strings.
- Duplicates are repetitions after the first with the same keys and values, whatever the order of the keys.
- Means use JSON numbers only and are rounded to six decimals. Avoid accounting amounts and repeated keys in one object.
- Limits: 1,000,000 bytes, 10,000 rows, 100 columns, 120 characters for each key, records without nested objects or arrays.

## Limits and permissions

The calculation is deterministic and runs in the browser, in an isolated frame without network or shared storage. It works without a model. The server builds the request from a closed list. The file is never uploaded, no command is generated and no result goes back to the agent.

This choice covers the single request. It does not revoke permissions that an IDE, a bridge, the file system or an external MCP server already has: an agent that can already read the file can still read it another way. Keep the originals outside folders shared with agents and never hand out database credentials. Detached mode is about the memory of the chat and does not guarantee a local model.

Direct MCP access, Qdrant search over restricted collections, running arbitrary code and generative inference on files are not options of this panel. Adding them needs a separate local service with a least-privilege identity, collections authorised for each user, input validation and a preview of anything that is meant to leave.
