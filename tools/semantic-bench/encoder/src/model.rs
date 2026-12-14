//! Load only the checkpoint pinned by this build. No network or executable model code.
use anyhow::{Context, Result, ensure};
use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::{BertModel, Config};
use ed25519_dalek::{Signature, VerifyingKey};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, io::Read, path::Path};
use tokenizers::{PaddingParams, Tokenizer, TruncationParams};

pub const DIM: usize = 384;
const MANIFEST: &[u8] = include_bytes!("../manifest.json");

fn verify(data: &[u8]) -> Result<Value> {
    let public: [u8; 32] = hex::decode(include_str!("../manifest.pub").trim())?.try_into().map_err(|_| anyhow::anyhow!("invalid public key"))?;
    let signature = Signature::from_slice(&hex::decode(include_str!("../manifest.sig").trim())?)?;
    VerifyingKey::from_bytes(&public)?.verify_strict(data, &signature)?;
    Ok(serde_json::from_slice(data)?)
}

pub fn manifest() -> Result<Value> {
    verify(MANIFEST)
}

fn read(dir: &Path, name: &str, manifest: &Value) -> Result<Vec<u8>> {
    let spec = &manifest["files"][name];
    let size = spec["size"].as_u64().context("unknown asset")?;
    let f = fs::File::open(dir.join(name)).with_context(|| format!("missing {name}"))?;
    ensure!(f.metadata()?.len() == size, "incorrect size for {name}");
    let mut bytes = Vec::with_capacity(size as usize);
    f.take(size + 1).read_to_end(&mut bytes)?;
    ensure!(hex::encode(Sha256::digest(&bytes)) == spec["sha256"], "checksum failed for {name}");
    Ok(bytes)
}

pub struct Encoder {
    tokenizer: Tokenizer,
    bert: BertModel,
}

impl Encoder {
    pub fn load(dir: &Path) -> Result<Self> {
        let manifest = manifest()?;
        let config: Config = serde_json::from_slice(&read(dir, "config.json", &manifest)?)?;
        let mut tokenizer = Tokenizer::from_bytes(read(dir, "tokenizer.json", &manifest)?).map_err(anyhow::Error::msg)?;
        let pad_id = tokenizer.token_to_id("<pad>").context("missing pad token")?;
        tokenizer.with_padding(Some(PaddingParams { pad_id, pad_token: "<pad>".into(), ..Default::default() }));
        tokenizer.with_truncation(Some(TruncationParams { max_length: 512, ..Default::default() })).map_err(anyhow::Error::msg)?;
        let vb = VarBuilder::from_tensors(crate::weights::load(dir, &manifest["files"]["model.safetensors"])?, DType::F32, &Device::Cpu);
        let bert = BertModel::load(vb, &config)?;
        Ok(Self { tokenizer, bert })
    }

    pub fn encode(&self, inputs: &[&str]) -> Result<(Vec<Vec<f32>>, usize)> {
        ensure!(!inputs.is_empty(), "empty batch");
        let enc = self.tokenizer.encode_batch(inputs.to_vec(), true).map_err(anyhow::Error::msg)?;
        let len = enc.first().context("no encodings")?.len();
        let shape = (enc.len(), len);
        let ids = Tensor::from_iter(enc.iter().flat_map(|e| e.get_ids().iter().copied()), &Device::Cpu)?.reshape(shape)?;
        let mask: Vec<u32> = enc.iter().flat_map(|e| e.get_attention_mask().iter().copied()).collect();
        let tokens = mask.iter().sum::<u32>() as usize;
        let mask = Tensor::from_vec(mask, shape, &Device::Cpu)?;
        let hidden = self.bert.forward(&ids, &ids.zeros_like()?, Some(&mask))?;
        let weights = mask.to_dtype(DType::F32)?.unsqueeze(2)?;
        let pooled = hidden.broadcast_mul(&weights)?.sum(1)?.broadcast_div(&weights.sum(1)?)?;
        let normalized = pooled.broadcast_div(&pooled.sqr()?.sum_keepdim(1)?.sqrt()?)?.to_vec2::<f32>()?;
        for v in &normalized {
            ensure!(v.len() == DIM && (dot(v, v) - 1.0).abs() < 0.0001, "invalid embedding");
        }
        Ok((normalized, tokens))
    }

    /// Bounded overlapping mail passages, split at UTF-8 token boundaries. Report partial coverage.
    pub fn passages(&self, header: &str, body: &str) -> Result<(Vec<String>, bool)> {
        let text: String = body
            .lines()
            .filter(|l| !l.trim_start().starts_with('>'))
            .take_while(|l| *l != "-- ")
            .flat_map(|l| l.chars().chain([' ']))
            .take(16385)
            .collect();
        let text = text.trim();
        let tokenize = |s: &str| self.tokenizer.encode(s, false).map_err(anyhow::Error::msg);
        let width = 384usize.saturating_sub(tokenize(header)?.len()).max(64);
        let mut offset = 0;
        let mut parts = Vec::new();
        // Tokenizer truncation at 512 lets each iteration inspect just enough for one passage.
        while offset < text.len() && parts.len() < 6 {
            let rest = &text[offset..];
            let window = rest.char_indices().nth(2048).map_or(rest, |(at, _)| &rest[..at]);
            let encoded = tokenize(window)?;
            let tokens = encoded.get_offsets();
            if tokens.len() <= width {
                parts.push(format!("{header}{window}"));
                offset += window.len();
            } else {
                let end = tokens[width - 1].1;
                let next = tokens[width - 32].0;
                ensure!(next > 0 && window.is_char_boundary(next) && window.is_char_boundary(end), "token offsets");
                parts.push(format!("{header}{}", &window[..end]));
                offset += next;
            }
        }
        if parts.is_empty() {
            parts.push(header.into());
        }
        Ok((parts, offset < text.len() || text.chars().count() >= 16384))
    }

    pub fn parity(&self) -> Result<f32> {
        let reference: Vec<Value> = serde_json::from_str(include_str!("../reference.json"))?;
        ensure!(reference.len() == 4, "incomplete reference set");
        let texts: Vec<_> = reference.iter().map(|v| v["text"].as_str().context("missing text")).collect::<Result<_>>()?;
        let (result, _) = self.encode(&texts)?;
        let mut worst = 1.0_f32;
        for (actual, r) in result.iter().zip(reference) {
            let expected: Vec<f32> = serde_json::from_value(r["vector"].clone())?;
            ensure!(expected.len() == DIM, "invalid reference");
            worst = worst.min(dot(actual, &expected));
        }
        ensure!(worst >= 0.9999, "reference mismatch: minimum cosine {worst}");
        Ok(worst)
    }
}

pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_corruption() -> Result<()> {
        let m = verify(MANIFEST)?;
        let mut bytes = MANIFEST.to_vec();
        bytes[0] ^= 1;
        assert!(verify(&bytes).is_err());
        let dir = std::env::temp_dir().join(format!("e5-test-{}", std::process::id()));
        fs::create_dir(&dir)?;
        assert!(read(&dir, "config.json", &m).is_err());
        fs::write(dir.join("config.json"), vec![0u8; 655])?;
        let rejected = read(&dir, "config.json", &m).is_err();
        fs::remove_file(dir.join("config.json"))?;
        fs::remove_dir(dir)?;
        assert!(rejected);
        Ok(())
    }
}
