//! Read directly into the final f32 vectors. Avoid holding a second 471 MB checkpoint.
use anyhow::{Result, ensure};
use candle_core::{Device, Tensor};
use safetensors::tensor::{Dtype, Metadata};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs::File, io::Read, path::Path};

pub fn load(dir: &Path, spec: &serde_json::Value) -> Result<HashMap<String, Tensor>> {
    let mut file = File::open(dir.join("model.safetensors"))?;
    ensure!(Some(file.metadata()?.len()) == spec["size"].as_u64(), "wrong weight file size");
    ensure!(cfg!(target_endian = "little"), "requires a little-endian CPU");
    // Pin the exact header, including its length, before trusting shapes or allocating tensors.
    let mut header = [0u8; 8 + 22456];
    file.read_exact(&mut header)?;
    ensure!(
        hex::encode(Sha256::digest(header)) == "63c7ecb3771a4482e2629ca157af7ad3199cfda1195268f6db5451fe2167b751",
        "unexpected checkpoint header"
    );
    let metadata: Metadata = serde_json::from_slice(&header[8..])?;
    let mut sorted: Vec<_> = metadata.tensors().into_iter().collect();
    sorted.sort_by_key(|(_, info)| info.data_offsets.0);
    let mut hash = Sha256::new();
    hash.update(header);
    let mut tensors = HashMap::new();
    let mut cursor = 0;
    for (name, info) in sorted {
        let (start, end) = info.data_offsets;
        ensure!(start == cursor && end >= start, "non-contiguous checkpoint");
        cursor = end;
        let size = end - start;
        if name == "embeddings.position_ids" {
            // Candle generates the sequence positions. Include the unused buffer in the hash.
            let mut bytes = vec![0u8; size];
            file.read_exact(&mut bytes)?;
            hash.update(bytes);
            continue;
        }
        ensure!(info.dtype == Dtype::F32 && size.is_multiple_of(4), "expected float32 weights");
        let mut values = vec![0f32; size / 4];
        let bytes = bytemuck::cast_slice_mut::<f32, u8>(&mut values);
        file.read_exact(bytes)?;
        hash.update(bytes);
        tensors.insert(name, Tensor::from_vec(values, info.shape.as_slice(), &Device::Cpu)?);
    }
    ensure!(hex::encode(hash.finalize()) == spec["sha256"], "checksum failed for model.safetensors");
    Ok(tensors)
}
