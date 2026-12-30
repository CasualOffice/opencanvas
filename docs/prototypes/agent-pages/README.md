# Agent pages prototype (approved 2026-12-29)

Drafted 2026-12-29 for AP-00 ([docs/45](../../45-AGENT-PAGES.md)); approved by the owner on 2026-12-29 (ADR-011 gate).
Approved Artifact: https://claude.ai/artifact/DZ7erEhgeehXNQjzJqcUiG (version 1798555450-49c9).

`agent-pages.html`, two ways. **Agent as a user**: Ask an agent, The page it made (comment and get a
reply), Manage agents. **Your AI, as you**: Write a page (working, stopped, agent lost, viewer), Review changes (replace,
insert, delete, blocked image; editor and viewer), Comment, Connect, Consent. Tokens are the editor's
own (`web/packages/ui/src/tokens.css`); the review and progress bars follow `assistant-approved`.
Sample data is invented.
**Only "Your AI, as you" is built.** The owner decided on 2026-12-29 that agents as users get no UI
changes, so the "Agent as a user" scenes only illustrate the flow.
