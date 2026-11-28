![QUERi cover artwork](https://raw.githubusercontent.com/WickedPitch/WickedPitch-Showcase/main/assets/screenshots/queri-cover.png)

# QUERi

**Independent Personal Intelligence**

*Beyond conversation.*

Kevin Masters | WickedPixel Studio

QUERi explores how a personal intelligence system can keep memory, evidence and permission decisions under its owner's control as inference models change. This publication-scoped demo puts that idea into a short terminal exercise. A rehearsal notice schedules a meeting for April 9. A performer reports that it took place on April 10. Ask QUERi what happened, compare the accounts and open the lines behind the answer.

## Prerequisites and installation

Use a Unix machine with Rust and Cargo 1.96 or later and a C toolchain for bundled SQLite. Validation ran on Apple silicon macOS. The optional live build also uses system TLS and requires OpenSSL development libraries and pkg-config on typical Linux installations. Python 3 is needed only for the process tests.

Open a terminal in this project's directory. One command builds and starts the offline experience.

```sh
cargo run --locked
```

The first build downloads public crates. Once built, `./target/debug/queri-demo` runs without Cargo, network access, credentials or model weights. Both synthetic documents are embedded in the binary.

## Offline quickstart

Enter these lines at the prompt. The offline backend streams fixed, deterministic text. The lookup, permission checks and SQLite writes are real.

```text
Remember the stage color is amber
What did I ask you to remember?
/allow docs
When was the rehearsal?
Compare those accounts
/source notice.md:2
/quit
```

Start again from the same directory and enter `/recall`. You should see `Your saved note: the stage color is amber`. A new session requires a fresh document grant. Type `/help` for the walk-through. Press Ctrl-C during a stream to discard the incomplete turn.

## Example interactions

```text
you > When was the rehearsal?
Deterministic stub > [notice.md:2] On 2026-04-03, the rehearsal meeting was scheduled for April 9.
[response.txt:2] The rehearsal meeting took place on April 10, not April 9.
```

After that lookup, “Compare those accounts” distinguishes a planned date from a reported event and prints the evidence again. Try `/find badge` and then `/compare` to see a disagreement the two sources leave unresolved. `/source response.txt:1` opens the performer's exact wording. `/deny docs` ends read permission immediately.

## Architecture and verified capabilities

| Component | Behavior exercised |
| --- | --- |
| Terminal controller | Recognizes a small set of English requests and explicit commands. Keeps document grants in session memory. |
| Episodic memory | Stores completed prompts and answers in SQLite. Recalls a note, previous message or previous search across process restarts. |
| Retrieval and comparison | Searches two synthetic documents, resolves each matching line and applies two rehearsal-specific comparison rules. |
| Inference | Streams a deterministic local answer by default. The optional HTTP adapter uses the same completion and persistence path. |
| Governance | Gates reads by catalog membership and session grant. Previews a single outbound message for approval. Drops an interrupted turn. |

The source-level design, caps and replacement boundaries are described in [Architecture](docs/ARCHITECTURE.md). Test commands, observed results and the limits of provider validation are in [Validation](docs/VALIDATION.md).

## Optional live inference

Choose an OpenAI-compatible Chat Completions endpoint and model you are authorized to use. Set the variables below in your shell. If the provider requires a credential, supply `QUERI_DEMO_API_KEY` through your environment or local secret manager. The demo has no hosted service or funded account.

```sh
cargo run --locked --features live
```

Enter `/live Write one sentence about a rehearsal.` to preview the destination, model and exact message (non-ASCII characters appear escaped). Enter `/send` to authorize one request or `/cancel` to discard it. Another command replaces or clears the preview. Ordinary conversation still runs locally. Provider processing and charges can continue after local cancellation.

The adapter targets text streams with `max_tokens`, one choice, a normal stop and a terminal `[DONE]` event. A real provider run is **UNVERIFIED**. Loopback tests exercise the wire format and authorization. [Chat Completions API](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create)

## Configuration

| Variable | Default | Meaning |
| --- | --- | --- |
| `QUERI_DEMO_STATE_DIR` | `.queri-demo` under the working directory | Dedicated private directory for `episodes.sqlite3`. Use an existing trusted parent. The demo creates the final directory with mode 0700. |
| `QUERI_DEMO_ENDPOINT` | Unset | Full endpoint ending in `/chat/completions`. HTTPS, or HTTP on numeric loopback for a local server. No URL credentials, query or fragment. |
| `QUERI_DEMO_MODEL` | Unset | Provider model ID. Required to preview a live request. |
| `QUERI_DEMO_API_KEY` | Unset | Optional bearer credential for the approved endpoint. |

## Permission boundaries and limitations

- The catalog contains only `notice.md` and `response.txt`. Session grants permit local lookup. The application has no document import, shell, OS automation or general file tool.
- SQLite stores completed interactions in plaintext under a private directory. Use synthetic inputs. People and processes with access to your account can read these records. Use a different state directory for a separate history.
- The live request contains only the message you explicitly preview, plus the model and generation parameters. Keys travel in the authorization header. History, notes and retrieved passages have no automatic outbound path. Text you manually paste into the message will reach the selected endpoint after approval.
- Search uses literal words. The two comparison rules apply only to the bundled rehearsal exercise. Citations establish the words and line location in the compiled catalog. They cannot establish whether either witness is correct.
- Live output is untrusted provider text. It cannot invoke a tool. An interrupted stream may have displayed partial text before the turn was discarded. The archive grows with completed turns.

## Development objectives and relationship to private QUERi

The private project investigates persistent, model-independent cognitive orchestration. This demo reuses transport framing and synthetic documents. Its narrow controller, episodic schema, comparison rules and permission checks were written for this exercise. The private cognitive mechanisms, integrations, training assets, model weights and owner data are outside its scope.

Independently trained model intelligence, generalized autonomous execution, adaptive learning, native multimodal generation and responsive intelligent environments are development objectives. This release demonstrates the bounded text workflow described above.

## AI-assisted development

Kevin Masters defined the architecture, functional requirements, governance, development direction and criteria for behavioral evaluation and acceptance. OpenAI Codex assisted with source implementation, debugging, corrective iterations, test execution and technical refinement. Final evaluation and release decisions belong to the owner.

## License

Copyright © 2026 Kevin Masters | WickedPixel Studio. You may inspect the source and build and run the demo locally for evaluation. Commercial reuse, redistribution and distribution of derivative works require separate written permission. The owner reserves proprietary technology, trademark and brand rights. Third-party licenses and applicable GitHub platform rights continue to apply. See the [evaluation license](LICENSE) for the full terms.
