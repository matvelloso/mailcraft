# Local semantic search for MailCraft

Proposed implementation plan for Windows, macOS and Linux. This document describes design decisions and acceptance targets. The [Phase 1 benchmark](../tools/semantic-bench/README.md) runs independently of the client. Native performance validation is still required on each supported CPU and OS combination before release.

## Phase 2 desktop pilot

The native client can now show a separate ranked list of up to eight mail results above the normal search results. The panels use the same query. The standard list remains available if the model is missing or still loading. Click a ranked hit to reveal the original message. If the message is outside the keyword results, MailCraft opens its folder.

From the repository root, build the feature and try it on synthetic mail. If the verified bundle from Phase 1 already exists, skip the first command. For an offline install, replace `--download` with a directory holding the three pinned assets.

```sh
cargo run --locked --release --manifest-path tools/semantic-bench/Cargo.toml -- install --download tools/semantic-bench/bundle
cargo run --locked -p mailcraft --features semantic -- --sample
```

1. In the sample Inbox, choose **Current folder** from the scope menu. Check **Semantic search** beside the advanced search arrow in the search box. You can toggle it before or during a search without clearing your words.
2. Search for *permission to start printing the festival artwork*. The approval request from Print Shop should appear among the ranked hits, even with zero exact matches.
3. **Stop** or **Off** disables the pilot and unloads the model. **Clear semantic index** in the scope menu also removes the account's cached vectors and asks the OS to forget the key. Enablement lasts for the current session and account. The shared model files remain installed.

Set `MAILCRAFT_SEMANTIC_MODEL` to an absolute bundle directory, or place the bundle in `semantic-model` beside the executable. Development builds also look in `tools/semantic-bench/bundle`. Without a local model, enabling semantic search offers a separate **Download** button. It fetches the three files from the fork’s revision-specific model release only after confirmation and verifies them against the signed manifest. See the [release guide](fork-releases.md). If the semantic panel reports a failure, verify the bundle with the [standalone benchmark](../tools/semantic-bench/README.md). A build without the feature has no model dependency or semantic controls.

### Coverage and privacy

- Interactive, plain-text mail searches for a single account only. All Mailboxes, advanced expressions, quotation marks, filters, Search Folders and other modules retain normal search. The pilot skips trash, junk, deleted messages and known S/MIME-encrypted messages. The worker never requests decryption or downloads. Calendar and file contents are later phases.
- After local keyword search completes, the desktop worker considers the first 5,000 eligible summaries in scope, starting with the folders on view. It reads locally indexed text or a cached small message, falling back to its preview. Each message contributes at most six overlapping passages. A plus after the count indicates a limit was reached. The count measures processed messages, not full-body coverage.
- The encoder is shared with the benchmark. Inference runs outside the UI, on a three-thread CPU pool. Each newer request supersedes previous results. Keyword and vector ranks combine by reciprocal rank fusion. The results are suggestions, including when no strong match exists.
- The memoization cache keeps up to 8,192 content hashes and vectors encrypted with AES-256-GCM under a per-account key in the OS credential store. Text, source IDs and snippets are not stored in this cache. Only currently eligible messages can supply hits. Obsolete vectors can remain until eviction or explicit clearing. The sample mailbox, memory stores and machines without a usable credential store use memory only. After two idle minutes the worker releases the encoder and in-memory cache.
- This is an on-demand pilot. It does not continuously index an entire account in advance. Interrupted work resumes by reusing available cached passages on the next search. Test packaged builds and OS credential access on each platform before rollout.

### Developer verification

Run these tests with the local bundle installed. The ignored native test uses only synthetic mail.

```sh
cargo test --locked -p mailcraft --features semantic --bin mailcraft desktop::semantic -- --include-ignored
cargo test --locked -p mailcraft-ui-egui --lib semantic::tests
```

## Target design for later phases

## What people can find

Add **Everything** to the existing search scope menu in Mail and Calendar. Keep the current module as the default until the user picks another scope. Everything searches all enabled accounts within the user's selected sources. Show a single ranked list with **Mail**, **Events** and **Files** filters.

For example, searching for *where did we agree to delay the launch?* could return a message saying “move shipping to June”, a meeting called “Release schedule review” and slide 8 of a presentation. Show the matching passage, source, date and account. Enter opens the original message, the meeting occurrence or the file at the matching location. If the viewer cannot jump there, open the parent and identify the page, slide or sheet. Preserve the query and scroll position when returning.

Keep exact search available from the first frame. Offer **Exact** and **Hybrid** modes in Everything. Enable Hybrid after explicit local model setup. Keep saved searches, rules, CLI commands and automation deterministic unless they explicitly request semantic ranking. No generated answers or cloud inference are required.

## Architecture in this fork

Keep the existing [keyword index](architecture.md#the-index) and [local sync cache](sync.md). The current [MIME indexer](../crates/mime/src/attachments/index_text.rs) deliberately avoids decoding large files. Preserve that fast path. Calendar search already has [event matching](../crates/engine/src/session/pim/find.rs) and [navigation](../crates/ui-egui/src/panes/calendar/found.rs).

| Layer | Proposed change |
| --- | --- |
| `mailcraft-model` | Define portable source references, revisions, scopes, filters, ranked hits, locators, coverage and request IDs. Add jobs and events for queries, progress, cancellation and maintenance. |
| `mailcraft-mime` | Expose bounded text blocks with MIME part identities. Share Office parsing with previews. Keep inference out of these crates. |
| `mailcraft-store` | Add a rebuildable per-account index under `search/semantic/v1/` alongside `search/v1/`. Track live source revisions, chunk IDs, coverage, pending work and published generations. |
| New native `mailcraft-semantic` crate | Own model loading, tokenization, inference and vector retrieval behind replaceable Rust interfaces. Depend on lower layers only. No engine or UI imports. |
| `mailcraft-net` and desktop app | Schedule native work alongside [index maintenance](../crates/net/src/worker/indexing.rs). Share one model across accounts. Pass committed calendar changes or immutable snapshots to the worker. Never read live UI state on a worker thread. |
| `mailcraft-engine` and `mailcraft-ui-egui` | Extend [search coordination](../crates/engine/src/session/searching/run.rs) and the [search bar](../crates/ui-egui/src/app/chrome/bars.rs). Merge bounded result pages, validate scope, display progress and open hits. Keep the session free of threads and I/O. |

Use a native feature flag. Keep inference dependencies out of the portable crate graph. Unsupported builds, including the browser initially, retain existing search and can open the same accounts.

## Model and platform decision

Start with [multilingual E5 small](https://huggingface.co/intfloat/multilingual-e5-small) using [Candle](https://github.com/huggingface/candle) on CPU and a Rust tokenizer. The [checkpoint configuration](https://huggingface.co/intfloat/multilingual-e5-small/blob/main/config.json) uses BERT. The [published assets](https://huggingface.co/intfloat/multilingual-e5-small/tree/main) include roughly 471 MB of weights plus a 17 MB tokenizer. A shared model directory avoids a copy per account. Treat compatibility, memory and speed as the first engineering gate.

- Use the model's query and passage prefixes, attention-mask-aware mean pooling and L2 normalization. Compare 384-dimensional outputs to frozen reference vectors before indexing real data. Limit input to 512 tokens including metadata and special tokens.
- Pin weights, tokenizer, preprocessing and pooling in a signed manifest with hashes. Verify redistribution terms and notices before shipping. Support an optional download with size shown, plus offline installation of the same verified bundle. No runtime Python, external database service or required GPU.
- Test clean installs on Windows x64 and ARM64, macOS Intel and Apple silicon, and Linux x86-64 and ARM64. Exercise Linux AppImage, deb/rpm and Flatpak permissions, macOS universal packaging and Windows installers. Check baseline CPUs without optional instruction sets. Require actual inference tests on hardware before claiming support.
- If CPU targets fail, benchmark a smaller or quantized encoder against the same corpus. Test acceleration separately. Never mix model versions in one vector space. Keep the old generation searchable during migration when disk permits. Otherwise offer an explicit rebuild with keyword fallback.

## Content and identity

| Source | Searchable content and identity | Special handling |
| --- | --- | --- |
| Mail | Account, folder, UIDVALIDITY and UID from `MessageKey`, plus content revision. Subject, participants, visible plain text or sanitized HTML. | Suppress repeated signatures and quoted history for embeddings only. Keep exact matches. Reuse passage vectors across moves and copies within an account. Reconcile folder validity resets. |
| Calendar | Account, calendar ID, event UID and recurrence ID. Title, description, location, organizer and permitted attendees. | Embed the series once and changed exceptions separately. Resolve dates through the existing recurrence engine, including exclusions, moved instances, time zones and all-day rules. Never expand an infinite series into the index. |
| Files | Parent reference, MIME part path, filename, media type, content digest and extraction version. Allow calendar file references when the provider supplies local bytes. | Keep page, slide, sheet and cell range, or paragraph offsets. Deduplicate bytes per account, retain all authorized parents and apply filters before choosing one. |

Split at paragraphs and headings, initially targeting 256–384 tokens with 32 tokens of overlap. Include compact context in each passage and hash the actual model input. Store changing metadata like folder, read state and dates separately. Preserve original text offsets for snippets. Do not re-embed a message when only flags change.

**File coverage** starts with TXT, CSV, HTML, text PDFs, DOCX, PPTX and XLSX. Reuse the [Office reader](../crates/mime/src/attachments/office.rs) where possible. Its preview caps make it unsuitable as a silent full-document index. Stream bounded blocks, repeat table headings, and mark clipped files as partial. Verify PDF text extraction separately from rendering. Add OCR for scans and images in a later optional offline component. Audio, video and unsupported formats initially match on names and metadata only.

Run untrusted document parsing in a restricted helper with no network, no macros or external resources, bounded decompression, memory, time, nesting and page counts. Terminate and quarantine failed jobs by content hash. Report metadata-only, pending download, unsupported, protected, partial and failed states. Search only cached content by default. Offer an explicit download action for missing bodies and files.

## Query and ranking

1. Parse scope, dates, people, file types, exclusions and quoted phrases first. Keep structured constraints mandatory in both retrieval paths. Resolve calendar dates in the user's zone. A sender constraint applies to mail and its attachments, while an organizer constraint applies to events. Explain incompatible scopes.
2. Start keyword search immediately. Reuse mail and event matching, and add a fielded text index over extracted file blocks for exact citations, identifiers and filenames. Embed only the remaining free text after a short debounce. Filter-only queries bypass inference.
3. Search allowed account partitions in parallel with bounded concurrency. Prefilter by live revision and metadata. For selective filters, scan the eligible vectors directly. Otherwise overfetch approximate candidates and retry with a wider search if filtering leaves too few. Recheck authorization before displaying any snippet or opening a hit.
4. Start with 100 candidates per retrieval path and source type. Collapse repeated chunks to the best passage per item before reciprocal rank fusion, initially using the sum of `1 / (60 + rank)`. Give exact identifiers and filenames priority. Group duplicate files and related thread hits without hiding matching attachments. Tune with relevance judgments.
5. Return up to 50 results per page. Discard late responses using monotonically increasing request IDs. Preserve keyboard selection by source ID when semantic hits arrive. Show which accounts and file types are still indexing. A failed model load must leave keyword search usable.

## Scaling and maintenance

Use a durable low-priority queue with idempotent work keyed by source revision and model fingerprint. Prioritize queries, new mail and nearby events, then recent mail, older folders and large files. Start with one inference worker, small length-bucketed batches and a bounded token budget. Yield between batches to sync, imports and user activity. Pause backfill on battery saver, low space or manual pause. Persist checkpoints and reconcile on startup to recover missed changes.

Use immutable per-account segments with a small writable delta, one writer lease and atomic manifest publication. Start with exact normalized dot products for small sets. Benchmark at 50k, 500k and 5M **chunks**. When exact search exceeds its latency budget, introduce a disk-backed inverted file index with coarse clusters and quantized vectors. Probe a tunable number of clusters, merge with the exact delta and rerank the shortlist. Compare with exhaustive retrieval. Bound the page cache, keep cold partitions on disk and avoid loading the entire corpus into RAM.

| Chunks | 384-dimensional float32 | 384-dimensional int8 |
| ---: | ---: | ---: |
| 50,000 | 76.8 MB | 19.2 MB |
| 500,000 | 768 MB | 192 MB |
| 5,000,000 | 7.68 GB | 1.92 GB |

These are decimal vector payloads only. Measure scale factors, metadata, keyword postings, extracted text, model memory, temporary rebuild space and any higher-precision rerank store separately. Do not keep both representations by default. Estimate time remaining from observed tokens per second and queued tokens. Show disk use and allow account, folder, age and attachment-size limits.

Treat derived data as sensitive. Use authenticated encryption for stored vectors, snippets and indexes with per-account keys protected by OS credential storage. If keys are unavailable, pause persistent indexing. Exclude decrypted S/MIME and OpenPGP contents by default. Respect calendar redaction, shared access changes and account exclusions. Never log text, queries or vectors. Immediately invalidate deleted or inaccessible sources, reject stale queued writes and compact unreachable chunks. On account removal or **Clear search data**, stop jobs, discard keys and remove derived files. Provide a separate option to delete the shared model.

## Delivery and release gates

| Milestone | Demonstrable outcome |
| --- | --- |
| 1. CPU feasibility and evaluation | Load the same pinned model on each target, compare reference vectors, measure cold load, resident memory, latency and sustained indexing on synthetic data. Validate signed offline installation and fallback. |
| 2. End-to-end mail slice | Search one sample account from the real search bar. Find a paraphrase, open the message, restart offline, move and delete it, and verify no stale hit. Include cancellation, progress and data clearing. |
| 3. Calendar and Everything | Merge mail and events across accounts, enforce filters, and test private calendars, recurring meetings, exceptions and shared access revocation. |
| 4. File contents | Add bounded extraction, lexical and semantic matches, precise locators, duplicate handling and coverage indicators. Test malformed, encrypted, scanned and oversized files. |
| 5. Large archives and distribution | Benchmark exact versus approximate search, tune resource limits, test interrupted upgrades and low disk, then validate packaged builds on all target operating systems. Ship behind opt-in until the gates pass. |

Proposed release targets, measured in release builds on documented reference machines:

- At 500k chunks, warm p95 first keyword page within 150 ms and hybrid top 50 within 500 ms of query submission. At 5M chunks target 1 second for warm hybrid results. Measure cold start separately. Keep indexing and inference off the UI thread and preserve the existing 6 ms foreground search budget.
- Maintain at least 95% recall@20 against exhaustive vector search on eligible items. On a labeled multilingual benchmark covering all three sources, target a 10% relative improvement in nDCG@10 over keyword-only search, with no loss on exact identifier lookups. Include queries with no relevant results.
- Require zero cross-account leaks, stale deleted hits, private-event disclosures or network requests during offline search. Exercise crash recovery, account removal, cancellation, corrupted segments, model upgrades and cache eviction. Extend MailCraft's existing 50k-message fixture with synthetic meetings, duplicate files, long documents and known answers.

**Phase 1 decision:** continue evaluating the encoder for an opt-in pilot. Load it lazily, share one instance across accounts, prioritize interactive requests and checkpoint background work between batches. Before enabling large backfills, compare lower-memory encoders and benchmark mixed-length batches under foreground load. Keep storage and model selection provisional pending the native platform runs.
