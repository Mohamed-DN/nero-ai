# Receive Sentinel Alerts on Telegram

1. In Telegram, write to `@BotFather`, send `/newbot` and keep the token it gives you.
2. Write any message to your new bot, then read your chat number (`message.chat.id`). Type the token when asked; it does not appear on screen.

   ```bash
   read -rs TOKEN
   curl -s --config - <<< "url = https://api.telegram.org/bot$TOKEN/getUpdates"
   ```

3. Set these for `nero-apid`, apply migration `009_sentinel_alerts.sql` if the database already exists, and restart.

   | Variable | Value |
   |---|---|
   | `NERO_TELEGRAM_BOT_TOKEN_FILE` | A file with the token, readable only by the service account (or `NERO_TELEGRAM_BOT_TOKEN`) |
   | `NERO_TELEGRAM_CHAT_ID` | The chat number |
   | `NERO_SENTINEL_REPORT_AT` | Hour and time zone of the daily report, such as `08:00 Europe/Rome`. Empty means no report |
   | `NERO_NOTIFY_LANG` | `en` or `it` |

4. Open **Sentinel DBA → Alerts** in the console and press **Test message**.

If the token was ever shown to someone, send `/revoke` to `@BotFather` and use the new one.

| Endpoint | Use |
|---|---|
| `GET /api/v1/sentinel/alerts` | Open and recently resolved alerts |
| `POST /api/v1/sentinel/alerts/{id}/acknowledge` | Take in charge: no more messages (admin) |
| `POST /api/v1/sentinel/alerts/{id}/resolve` | Close an alert that came from a log (admin) |
| `POST /api/v1/sentinel/notifications/test` | Send a test message (admin) |
| `POST /api/v1/sentinel/watch-log` | Read log lines for known faults (admin) |
