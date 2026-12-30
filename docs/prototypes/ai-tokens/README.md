# AI apps settings (AP-12), second design, approved 2026-12-30

The first design (a card on the "You" page) was rejected on 2026-12-30: no app shell, wrong font, no icons.
This one is built from the Workspace's real shell and stylesheets (`proto.css`, `app.css`, Geist, Lucide).

- "You" gets the same layout as admin Settings: Profile, Sign-in and security, AI apps.
- AI apps: a table like Members (access, last used, ends), connect in two steps, "Connected" once the app
  first uses its token, disconnect. States: connected, empty, limit reached, loading, could not load, turned off.
- Faults of the live app corrected here: `.btn.sec` also gets the card rules of `.sec` (misaligned pill
  buttons), the organisation chevron sits under the hide-sidebar button, setting rows are squeezed on phones.

Sample data is invented. Built in `web/packages/workspace/src/account.tsx`.
Artifact: https://claude.ai/artifact/4FXLDob5ktD2FQzrguNaUg
