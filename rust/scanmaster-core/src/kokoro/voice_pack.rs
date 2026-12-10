//! Reads Kokoro's `voices-v1.0.bin` - an NPZ file (a plain ZIP archive of
//! `.npy` arrays, one per voice, each shaped `(510, 1, 256)` float32) -
//! direct port of `KokoroVoicePack.cs`. No NumPy dependency needed: NPZ is
//! just a ZIP (this crate already depends on the `zip` crate for SMDX/EPUB/
//! DOCX), and `.npy`'s header is a small fixed-format text preamble parsed
//! directly here.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

pub struct KokoroVoicePack {
    // rows=510, cols=256 float32 per voice; row index = token count (0..509).
    voices: HashMap<String, Vec<Vec<f32>>>,
}

impl KokoroVoicePack {
    pub fn voice_ids(&self) -> Vec<&str> {
        self.voices.keys().map(|s| s.as_str()).collect()
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|e| format!("failed to open {}: {e}", path.display()))?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("failed to open NPZ/ZIP {}: {e}", path.display()))?;

        let mut voices = HashMap::new();
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let name = entry.name().map_err(|e| e.to_string())?.into_owned();
            if !name.to_lowercase().ends_with(".npy") {
                continue;
            }
            let voice_id = name[..name.len() - 4].to_string();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            voices.insert(voice_id, parse_npy(&bytes)?);
        }
        Ok(Self { voices })
    }

    /// Returns the `[256]` style vector for `voice_id` at the given token
    /// count, clamped to the pack's available rows (defensive fallback,
    /// matching the C# original - the model is only ever exercised with
    /// sequences shorter than the pack's 510 rows in practice).
    pub fn style_for(&self, voice_id: &str, token_count: usize) -> Result<&[f32], String> {
        let rows = self.voices.get(voice_id).ok_or_else(|| format!("Unknown Kokoro voice '{voice_id}'."))?;
        let row = token_count.min(rows.len().saturating_sub(1));
        Ok(&rows[row])
    }
}

fn parse_npy(bytes: &[u8]) -> Result<Vec<Vec<f32>>, String> {
    if bytes.len() < 10 || bytes[0] != 0x93 || &bytes[1..6] != b"NUMPY" {
        return Err("Not a valid .npy file.".to_string());
    }
    let major = bytes[6];
    let header_len_size = if major >= 2 { 4 } else { 2 };
    let header_len = if header_len_size == 2 {
        u16::from_le_bytes([bytes[8], bytes[9]]) as usize
    } else {
        u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize
    };
    let header_start = 8 + header_len_size;
    let header = std::str::from_utf8(&bytes[header_start..header_start + header_len])
        .map_err(|e| format!("invalid .npy header encoding: {e}"))?;
    let data_start = header_start + header_len;

    let descr = extract_quoted(header, "'descr':").ok_or_else(|| format!("could not parse .npy header: {header}"))?;
    let shape_str = extract_paren(header, "'shape':").ok_or_else(|| format!("could not parse .npy header: {header}"))?;
    if descr != "<f4" {
        return Err(format!("Unsupported .npy dtype '{descr}' (expected float32)."));
    }

    let dims: Vec<usize> = shape_str
        .split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.parse::<usize>().map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    if dims.len() != 3 || dims[1] != 1 {
        return Err(format!("Unexpected Kokoro voice shape ({dims:?}); expected (N, 1, 256)."));
    }

    let (rows, cols) = (dims[0], dims[2]);
    let mut result = Vec::with_capacity(rows);
    let mut offset = data_start;
    for _ in 0..rows {
        let mut row = Vec::with_capacity(cols);
        for _ in 0..cols {
            let v = f32::from_le_bytes([bytes[offset], bytes[offset + 1], bytes[offset + 2], bytes[offset + 3]]);
            row.push(v);
            offset += 4;
        }
        result.push(row);
    }
    Ok(result)
}

fn extract_quoted(header: &str, key: &str) -> Option<String> {
    let idx = header.find(key)?;
    let rest = &header[idx + key.len()..];
    let first_quote = rest.find('\'')?;
    let rest2 = &rest[first_quote + 1..];
    let second_quote = rest2.find('\'')?;
    Some(rest2[..second_quote].to_string())
}

fn extract_paren(header: &str, key: &str) -> Option<String> {
    let idx = header.find(key)?;
    let rest = &header[idx + key.len()..];
    let open = rest.find('(')?;
    let close = rest[open..].find(')')? + open;
    Some(rest[open + 1..close].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_npy(shape: (usize, usize, usize), data: &[f32]) -> Vec<u8> {
        let header = format!(
            "{{'descr': '<f4', 'fortran_order': False, 'shape': ({}, {}, {}), }}",
            shape.0, shape.1, shape.2
        );
        let mut header_bytes = header.into_bytes();
        // Pad so (10 + header_len) is a multiple of 64, per the real .npy spec,
        // then terminate with '\n' - not strictly required for this parser
        // (which only reads header_len bytes), but keeps the fixture realistic.
        header_bytes.push(b'\n');
        while (10 + header_bytes.len()) % 64 != 0 {
            header_bytes.insert(header_bytes.len() - 1, b' ');
        }

        let mut out = Vec::new();
        out.push(0x93);
        out.extend_from_slice(b"NUMPY");
        out.push(1); // major
        out.push(0); // minor
        out.extend_from_slice(&(header_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&header_bytes);
        for &v in data {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    #[test]
    fn parse_npy_reads_real_shape_and_values() {
        let data = vec![1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0];
        let bytes = build_npy((2, 1, 3), &data);
        let rows = parse_npy(&bytes).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], vec![1.0, 2.0, 3.0]);
        assert_eq!(rows[1], vec![4.0, 5.0, 6.0]);
    }
}
