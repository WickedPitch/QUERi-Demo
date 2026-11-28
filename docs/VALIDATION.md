# Validation record

**Local release candidate passed on November 26, 2026.** The tested host was Apple silicon, macOS 27.2.1, Rust/Cargo 1.96.0 and Python 3.15.2. A fresh temporary Cargo home fetched the 130 locked registry packages. A separate directory containing only the selected project sources built the default and optional configurations offline from that cache.

## Reproduce

Run these commands from the project root. The fetch requires registry access. The local HTTP fixture binds an ephemeral port on 127.0.0.1, uses a synthetic response and generates its test credential in memory. The process suite requires Unix terminal support and Python 3.9 or newer.

```sh
cargo fetch --locked
cargo fmt --all --check
cargo build --locked --offline
cargo test --locked --offline
python3 tests/session.py target/debug/queri-demo

cargo test --locked --offline --all-features
cargo clippy --locked --offline --all-targets --all-features -- -D warnings
cargo build --locked --offline --release --all-features
python3 tests/session.py target/release/queri-demo --live-fixture
```

## Observations

| Gate | Executed result |
| --- | --- |
| Build and isolation | Default debug, live debug and optimized live builds succeeded. Formatting and strict Clippy passed. The lockfile has one workspace package and 130 checksummed crates.io packages including target-specific dependencies. |
| Protocol | 23 Rust tests passed in each feature configuration. They cover fragmented UTF-8, event boundaries, line endings, size limits, invalid data and incomplete streams. |
| CLI and persistence | The default process suite passed eight cases. Four live-only cases were skipped. Separate processes recovered the note and previous search from SQLite. A state path containing spaces worked. |
| Retrieval, attribution and reasoning | The rehearsal question returned lines 2 of both documents. Tests compared each line with its fixture. A comparison survived restart with a fresh grant. The badge comparison reported unresolved delivery. |
| Permissions | Missing and revoked grants denied access. Unknown IDs, absolute and parent paths, invalid line numbers and shell commands were rejected. An unrelated SQLite schema and a symlink state directory were preserved. |
| External disclosure | The fixture recorded one approved request after canceled, expired and repeated approvals. The request contained exactly the manually entered message and configured parameters. Local notes and passages were absent. Generated command-like text left permissions unchanged. |
| Cancellation and recovery | Ctrl-C through a pseudo-terminal discarded a streamed note and returned control to the prompt. SIGINT also interrupted a stalled fixture response. Truncated streams and redirects failed without committing a live turn. A subsequent valid turn succeeded. Oversized input recovered on the following line. |
| Complete adapter suite | All 12 process tests passed against the optimized live-enabled binary. Captured output and the SQLite file omitted the synthetic bearer credential. |
| Startup and instructions | The README's default launch, direct binary launch, restart recall and optional live launch/preview were exercised. The cover URL served a 3,344 × 1,882 PNG. |
| Source release review | An explicit file manifest, SHA-256 comparison, credential and personal-information scans, dependency license inventory and independent-history inspection accompany the owner's local release review. |

## Corrections during validation

The first process run exposed a macOS path alias that SQLite rejected under its no-follow setting. The opener now resolves the trusted parent and preserves no-follow checks on the state directory and database. The process suite passed after the correction. A fresh registry cache resolved a read-only shared-cache issue. Loopback tests ran in a context that permitted a local listener. Strict Clippy also prompted a cleanup in the database metadata check. Both build modes and relevant regressions were rerun.

## Unverified scope

**Real provider inference is UNVERIFIED.** The fixture establishes local request and stream behavior. It cannot establish compatibility, pricing or availability for a particular hosted model. Other operating systems were not exercised. The release excludes hosted infrastructure and binary distribution.
