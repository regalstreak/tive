# iroh 1.7.0, changed in three places

Under MIT or Apache-2.0, as before. From crates.io, without its tests, examples and docs.

**Why:** iroh stops measuring relays once two with QUIC address discovery (UDP 7842) have answered.
A relay that is only reachable over HTTPS, as ours is, was therefore never measured and never
chosen, however near: bridges in India met their phones in California, at 500 ms and 50 KB/s.

**What:** `net_report.rs` and `net_report/report.rs`, marked `TIVE`: a full report waits up to 1.5 s
for relays without `quic`, their latency counts until the next one, and HTTPS latency, which takes
three round trips, is compared as one.

`socket/remote_map/remote_state.rs`: without a direct way, it is looked for every 15 s and not every 60.

`socket.rs`: a phone asks the relays where it is every 3 minutes and not every 25 seconds, which was
most of what it sent and got while nothing happened.

**When it can go:** once UDP 7842 of our server is open (then give our relay `quic` in
`remote::relay_mode`), or iroh does this itself. Remove this folder and the `patch` in `Cargo.toml`.
