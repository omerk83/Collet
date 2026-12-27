# Collet report relay

A Cloudflare Worker that files bug reports from Collet with a GitHub App, so users need no
GitHub account and no token. Every report goes to a private repository
(`omerk83/collet-reports`). If the person asked for a public copy, it also opens an issue in the
public repository (`PUBLIC_REPO`) and keeps the two in step.

- `POST /report` with `{reportId, title, body, label, screenshot, zip, public?}` (screenshot and
  zip base64; `public` is `{title, body, picture}`). It commits
  `reports/<yyyy-mm>/<report id>/screenshot.png` and `report.zip`, opens the private issue, then
  the public one, and links the public one from the private one only. The same `reportId`
  again carries on where the last try stopped, so it never makes a second issue.
- The public issue holds the text the person was shown, the report id and, only if `picture` is
  true, the screenshot, served from `GET /img/<report id>.png`.
- `POST /github` is the App's webhook. Closing, reopening and the labels `bug`, `idea`,
  `kernel-limit`, `fixed`, `duplicate`, `wontfix` are copied to the other issue of the pair.
  Nothing else is.
- It keeps no request logs. The sender's address is used only by the rate limit (five reports a
  minute). Its KV store holds issue numbers and public pictures.
- Limits: title 200 characters, text 20 000, zip about 26 MB.

## Deploy

Needs Node 20+ and a free Cloudflare account. From this folder:

    npx wrangler login
    npx wrangler kv namespace create STORE    # a new account only: its id goes in wrangler.toml
    npx wrangler secret put APP_ID            # the GitHub App's ID
    npx wrangler secret put INSTALLATION_ID   # the number at the end of the installation's address
    npx wrangler secret put PRIVATE_KEY < path/to/app-private-key.pem
    npx wrangler secret put WEBHOOK_SECRET    # a long random string
    npx wrangler deploy

In the App's settings on GitHub: set **Webhook URL** to `<address>/github`, the **Webhook
secret** to the same string, tick **Active**, and under **Permissions & events** subscribe to
**Issues**. The App needs **Contents** and **Issues** write, installed on the reports repository
and the public one; the relay asks for only what each step needs (issues only, in the public
one). `RELAY_URL` in `crates/collet-ui/src/report/mod.rs` is `<address>/report`. Never commit
the `.pem`.

## Test

    npm test
