# MailCraft semantic search feasibility benchmark

This standalone Rust workspace tests CPU inference before integrating it into MailCraft. It uses synthetic fixtures and never opens the user's account cache. The desktop app, its dependency graph, and browser build remain unchanged.

## Run on each machine

Use Rust 1.98 or later and a native toolchain. From this directory on macOS, Linux or Windows, run the following commands. The first two commands require internet access for dependencies and the model. Only the explicit download command invokes curl.

```sh
cargo build --locked --release
cargo run --locked --release --offline -- install --download bundle
cargo run --locked --release --offline -- bundle 50 > report.json
```

For an air-gapped installation, bring the native executable and a folder containing the three files listed in [manifest.json](encoder/manifest.json). Use an unused destination with an existing parent. On Windows, add the executable's `.exe` suffix. The tool accepts Unicode paths.

```sh
./target/release/mailcraft-semantic-bench install /path/to/offline-assets bundle
./target/release/mailcraft-semantic-bench bundle 50 > report.json
```

The installer stages files, verifies each SHA-256 and runs numerical parity checks before renaming the directory. It refuses to replace a bundle. Normal runs verify the embedded Ed25519-signed manifest and assets again. The bundled public key is a one-off benchmark trust anchor. The signature is local to this experiment and provides no upstream publisher identity. Production distribution requires a separately managed release signing key, rotation and review of model and dependency notices. Treat binary updates as trusted code changes.

If a bundle is missing, damaged or incompatible, the benchmark exits unsuccessfully with a diagnostic on stderr and a JSON keyword fallback signal on stdout. A future host should retain ordinary keyword search. MailCraft itself still uses its original search system. Delete the ignored bundle directory to remove the local model.

## What gets measured

- [Multilingual E5 small](https://huggingface.co/intfloat/multilingual-e5-small/tree/614241f622f53c4eeff9890bdc4f31cfecc418b3) uses 384 dimensions. Use the model's [retrieval conventions](https://huggingface.co/intfloat/multilingual-e5-small) for prefixed inputs, mask-aware averaging and normalization. The tokenizer limits sequences to 512 tokens. The loader pins this checkpoint's header and supports little-endian CPUs. A new checkpoint requires a reviewed header, asset manifest, signature and reference set.
- [Reference vectors](encoder/reference.json) were produced independently with PyTorch 2.8.0 and Transformers 4.56.2 from the pinned files. To reproduce them, load BertModel in evaluation mode and PreTrainedTokenizerFast with the supplied tokenizer JSON and pad token `<pad>`. Encode the four included strings as one padded batch with special tokens. Average the final hidden states across non-padding positions, L2 normalize and round to eight decimal places. Each Rust cosine must reach 0.9999. The benchmark requires no Python runtime.
- Verified load starts before asset verification. File system caches may be warm. First query measures one inference after loading. The warm query distribution includes tokenization, inference and brute-force cosine ranking of 14 passages. The four-worker Rayon pool is shared within the benchmark. Sampled peak memory polls process resident memory every 10 ms, or working set on Windows, and may miss brief peaks.
- Each round repeats 12 labeled queries, including Spanish queries against English text. Quality is scored once per unique query. Six emails, six event records including a weekly series and an exception, and two pages extracted from a generated PDF provide the candidates. These records test retrieval only. They do not exercise recurrence expansion, MIME ingestion, scanned documents or arbitrary untrusted PDFs.
- The two indexing workloads repeat four short email passages and longer versions made by repeating their content. Token counts exclude padding. Throughput includes encoding in batches of four. It excludes sync, file parsing, disk writes and vector indexing. Never infer million-item search latency from these timings.

## Validation

```sh
cargo fmt --check
cargo test --release --locked
cargo clippy --release --locked --all-targets -- -D warnings
```

Run on native Windows x64 and ARM64, Linux x86-64 and ARM64, and Intel and Apple silicon Macs. Save the JSON per target alongside CPU, memory, power mode and toolchain information. Compare identical workloads. Check the four vector comparisons, the correct PDF page and both meeting results, and investigate differing ranks. A cross-target Cargo check validates Rust compilation only. Sign off performance and packaging on actual target systems.

See the [search plan](../../docs/semantic-search.md) for the larger evaluation and application integration.
