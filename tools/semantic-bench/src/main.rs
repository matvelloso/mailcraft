//! Standalone, offline native feasibility benchmark.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]
mod corpus;
mod install;
use mailcraft_semantic as model;

use anyhow::{Context, Result, ensure};
use model::{Encoder, dot};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

fn rss() -> usize {
    memory_stats::memory_stats().map_or(0, |m| m.physical_mem)
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn run(dir: &Path, rounds: usize) -> Result<Value> {
    let start = Instant::now();
    let encoder = Encoder::load(dir)?;
    let load = ms(start);
    let resident = rss();
    let first = Instant::now();
    let _ = encoder.encode(&["query: How did the schedule change?"])?;
    let first_ms = ms(first);
    let cosine = encoder.parity()?;
    let docs = corpus::documents()?;
    let mut vectors = Vec::new();
    for group in docs.chunks(4) {
        let batch: Vec<_> = group.iter().map(|(_, s)| s.as_str()).collect();
        vectors.extend(encoder.encode(&batch)?.0);
    }
    let mut hits = Vec::new();
    let mut times = Vec::new();
    let mut top_one = 0;
    let mut top_three = 0;
    let mut reciprocal = 0.0;
    for round in 0..rounds {
        for (query, expected) in corpus::QUERIES {
            let input = format!("query: {query}");
            let now = Instant::now();
            let (q, _) = encoder.encode(&[&input])?;
            let mut scores: Vec<_> = vectors.iter().zip(&docs).map(|(v, (id, _))| (*id, dot(v, &q[0]))).collect();
            scores.sort_by(|a, b| b.1.total_cmp(&a.1));
            times.push(ms(now));
            if round == 0 {
                let rank = scores.iter().position(|(id, _)| *id == expected).context("missing target")? + 1;
                top_one += usize::from(rank == 1);
                top_three += usize::from(rank <= 3);
                reciprocal += 1.0 / rank as f64;
                hits.push(json!({"query":query,"expected":expected,"rank":rank,"first":scores[0].0}));
            }
        }
    }
    times.sort_by(f64::total_cmp);
    let percentile = |p: usize| times[(p * times.len()).div_ceil(100) - 1];
    let mut throughputs = Vec::new();
    for repeats in [1, 20] {
        let inputs: Vec<_> = docs.iter().take(4).map(|(_, s)| format!("passage: {}", s.trim_start_matches("passage: ").repeat(repeats))).collect();
        let batch: Vec<_> = inputs.iter().map(String::as_str).collect();
        let started = Instant::now();
        let mut tokens = 0;
        for _ in 0..rounds {
            tokens += encoder.encode(&batch)?.1;
        }
        let elapsed = started.elapsed().as_secs_f64();
        let n = batch.len() * rounds;
        throughputs.push(json!({"passages":n,"mean_tokens":tokens as f64/n as f64,
            "tokens_per_s":tokens as f64/elapsed,"passages_per_s":n as f64/elapsed,"elapsed_s":elapsed}));
    }
    let manifest = model::manifest()?;
    Ok(json!({
        "platform":std::env::consts::OS,"arch":std::env::consts::ARCH,"cpu_threads":rayon::current_num_threads(),
        "model":manifest["model"],"revision":manifest["revision"],"dimensions":model::DIM,
        "verified_load_ms":load,"rss_after_load_bytes":resident,"first_query_ms":first_ms,
        "min_reference_cosine":cosine,"warm_query_ms":{"n":times.len(),"p50":percentile(50),"p95":percentile(95)},
        "documents":docs.len(),"top1":top_one,"top3":top_three,"queries":hits.len(),"mrr":reciprocal/hits.len() as f64,
        "results":hits,"batch_size":4,"indexing":throughputs
    }))
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let dir = args.next().context("usage: mailcraft-semantic-bench MODEL_DIR [ROUNDS] or install SOURCE_DIR|--download DEST_DIR")?;
    rayon::ThreadPoolBuilder::new().num_threads(4).build_global()?;
    if dir == "install" {
        let source = args.next().context("specify --download or offline source")?;
        let dest = args.next().context("specify an unused destination")?;
        ensure!(args.next().is_none(), "unexpected argument");
        return install::install(Path::new(&source), Path::new(&dest));
    }
    let rounds = args.next().map(|v| v.to_string_lossy().parse::<usize>()).transpose()?.unwrap_or(10);
    ensure!((1..=1000).contains(&rounds) && args.next().is_none(), "expected 1–1000 rounds");
    let peak = Arc::new(AtomicUsize::new(rss()));
    let sample = Arc::clone(&peak);
    let (stop, rx) = std::sync::mpsc::channel::<()>();
    let sampler = thread::spawn(move || {
        while rx.recv_timeout(Duration::from_millis(10)).is_err_and(|e| e == std::sync::mpsc::RecvTimeoutError::Timeout) {
            sample.fetch_max(rss(), Ordering::Relaxed);
        }
    });
    let result = run(Path::new(&dir), rounds);
    drop(stop);
    sampler.join().map_err(|_| anyhow::anyhow!("memory sampler failed"))?;
    let mut report = match result {
        Ok(report) => report,
        Err(error) => {
            println!("{}", json!({"semantic_available":false,"fallback":"keyword"}));
            return Err(error.context("semantic benchmark unavailable"));
        }
    };
    report["semantic_available"] = json!(true);
    report["sampled_peak_rss_bytes"] = json!(peak.load(Ordering::Relaxed));
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
