# Keeping bug reports while offline, by mouse and keyboard (2026-12-24)

Build: main at 4386957 (PR 391), Xvfb. `COLLET_REPORT_RELAY` pointed at a fake server on this
machine and the browser at a script, so nothing was sent to GitHub or to the real relay.

| Check | Result |
|---|---|
| Save for later, the "N reports waiting" button | Pass |
| Send with the server not running: kept | Pass |
| Connection cut during the upload: kept | Pass |
| The server refuses (500): message shown, can Save for later | Pass |
| Four waiting reports after a restart | Pass |
| Send one, Send all, Remove (asks twice) | Pass |
| Send from the waiting list with no server: error shown, report stays | Pass |
| Exit during an upload | The report stays. The server already had it, so sending again files it twice |
| Public report: Open on GitHub, home folder taken out of the text, private copy sent | Pass |
| Edit the report after Save for later | **Send and Save for later stay grey** (report-saved-then-edited.png) |

Small things, not filed: a report with no title and no text can be saved and sent; the error for
no server ends in "io: Connection refused (os error 111)".

Not checked: Windows, a real network drop, and the real relay.
