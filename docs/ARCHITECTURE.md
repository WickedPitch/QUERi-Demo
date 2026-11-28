# How a turn runs

The Rust executable owns the input loop, the catalog grant and the database connection. Running it without arguments opens the same controller for a terminal or a pipe. The default Cargo feature set contains the deterministic backend. The optional `live` feature adds an HTTP/TLS client and JSON parsing.

## Following an evidence question

1. “When was the rehearsal?” selects a local catalog search. The controller checks the document grant.
2. The shelf visits two embedded documents in stable order, skipping headings. It matches whole words, resolves each document ID and 1-based line, and checks the resolved text against the passage before displaying it. A source request goes through the same grant and resolver. Absolute paths, traversal and unknown IDs have no catalog entry.
3. “Compare those accounts” loads the most recent completed search prompt from SQLite, checks today's session grant, repeats the lookup and classifies supported phrase pairs. Scheduled and reported dates receive distinct descriptions. Opposing badge accounts yield an unresolved result. Both rules attach the matching lines. The plan executes once with no retries, model-directed calls or recursive planning.
4. The deterministic backend emits the resulting text in chunks. Both backends return through the same completion boundary. A single SQLite insert records kind, time, prompt and answer only after successful completion. Cancellation or transport failure leaves the prior completed episodes available. The program displays a storage error if a completed response cannot be committed.

The two files in `workspace/` are the entire demo workspace. The build embeds their bytes. Updating the files requires a rebuild. Catalog reads never resolve against the host filesystem at runtime.

## Memory and scope

The note, previous-turn and previous-search queries read the latest matching episode by integer ID. A fresh connection creates its schema inside an immediate transaction and recognizes this application by SQLite application ID. Initialization refuses populated unrelated stores. The application expects its state directory and ancestors to be under the user's control. It checks directory mode, rejects a symlink state directory and rejects a symlink or multiply linked database file. Concurrent writers use SQLite transactions with a three-second busy timeout.

The read grant and any live preview end with the session. Replaying a search after a restart requires another read grant. Text previously displayed may remain in the local archive. There is no remote memory sync.

## Outbound inference and interruption

`/live` constructs an in-memory preview for one prompt. `/send` consumes it before making the request. The adapter sends one user message with the selected model, streaming enabled and a 256-token output request. It disables proxy discovery, redirects and automatic retries. The public decoder accepts fragmented server-sent events. The adapter checks choice index, role when present, textual content and completion state. It rejects tool calls, malformed frames and incomplete responses. Output is provisional until validation and the local insert finish.

| Bound | Value |
| --- | --- |
| Input | 4,096 bytes including line ending |
| Catalog | Two immutable documents, at most five non-heading passages |
| HTTP duration | 30 seconds |
| Stream / individual event | 262,144 / 32,768 bytes |
| Generated live text | 16,384 bytes |

Ctrl-C races the active generation future. Dropping that future stops the local receive loop even when the peer has stalled. It cannot recall bytes already sent. `/cancel` at the prompt clears a pending preview.

## Implementation provenance

The bounded server-sent event framing and its tests come from QUERi's transport implementation. Three diagnostic and compatibility methods compile only during testing. The rehearsal notice and performer response are original synthetic test fixtures. All three are independent of the private runtime.

The terminal dispatch, fixed offline text, SQLite episode table, catalog, two comparison rules, grant state, approval flow and HTTP adapter are demonstration-specific replacements. They expose the control flow linking memory, evidence, tools and inference. Private reasoning, governance internals, personal memory, training and experimental integrations are excluded.
