# Agent rules

Read [.ai/README.md](.ai/README.md) and [plan.md](plan.md) first.

- Code, names and comments are in English. Talk to the owner in Turkish.
- Never log or persist message content, phone numbers or keys outside the encrypted store planned in [plan.md](plan.md).
- Never add bulk or automatic messaging.
- Never send a message from a real account without the owner asking.
- After a change run `cargo fmt`, `cargo clippy --all-targets -- -D warnings` and `cargo test`.
- Wrap every user-visible string in `t("...")` and add its Turkish text in `src/i18n.rs` (a test enforces this).
- Keep both READMEs, the changelog and `.ai/` up to date.
