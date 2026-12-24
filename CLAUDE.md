# CLAUDE.md

Read `AGENTS.md` first, then `docs/ARCHITECTURE.md`.

- **The bridge owns all chat state.** Clients hold a replica. Never teach a client
  pi's protocol, and never identify a chat by anything but its `sid`.
- All bridge state lives in the one task in `hub.rs`; everything else messages it.
- Every scheduled run costs money: keep the minimum period, the concurrency caps
  and the run-now cooldown.
- The old apps, Node bridge, relay and CLI were removed; see
  `docs/ARCHITECTURE.md` §9.
