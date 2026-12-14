//! Shared utility functions for the core layer.

/// Returns the current time in milliseconds since the UNIX epoch.
#[inline]
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// FNV-1a hash for byte slices.
/// Used for fast content-addressable deduplication of OCR frames and text.
///
/// FNV-1a properties:
/// - Deterministic: same input always produces same hash
/// - Fast: single pass, no allocations
/// - Reasonable collision resistance for frame comparison use cases
#[inline]
pub fn fnv_hash_bytes(data: &[u8]) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x00000100000001B3;
    let mut hash = FNV_OFFSET;
    for &byte in data {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// FNV-1a hash for string slices (convenience wrapper).
#[inline]
pub fn fnv_hash_str(s: &str) -> u64 {
    fnv_hash_bytes(s.as_bytes())
}

/// Hash quantized RGB pixels while ignoring alpha and small color fluctuations.
/// This prevents minor lighting/background particle changes from triggering text translation.
/// Uses FNV-1a internally (see `crate::core::utils::fnv_hash_bytes` for the plain variant).
pub fn smart_hash(data: &[u8]) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x00000100000001B3;
    let mut h: u64 = FNV_OFFSET;

    for pixel in data.chunks_exact(4) {
        // Quantize each channel to 3 bits (8 levels) to ignore compression noise and dithering
        let r = u64::from(pixel[0] >> 5);
        let g = u64::from(pixel[1] >> 5);
        let b = u64::from(pixel[2] >> 5);
        let combined = (r << 6) | (g << 3) | b;

        h ^= combined;
        h = h.wrapping_mul(FNV_PRIME);
    }
    h
}

/// Enforces cache size limit by removing oldest entries if cache is full
pub fn enforce_cache_limit<K, V>(
    cache: &mut parking_lot::MutexGuard<indexmap::IndexMap<K, V>>,
    max_entries: usize,
) where
    K: Clone + std::hash::Hash + std::cmp::Eq,
{
    let max_entries = max_entries.max(1);
    if cache.len() >= max_entries {
        // Evict a small FIFO batch so inserting into a full large IndexMap does
        // not shift the entire cache on every frame or block translation.
        let batch = if max_entries >= 128 {
            max_entries / 10
        } else {
            1
        };
        let to_remove = (cache.len() - max_entries + batch).min(cache.len());
        cache.drain(..to_remove);
        tracing::debug!(removed = to_remove, "Evicted oldest cache entries");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smart_hash_keeps_all_color_bits_and_samples_every_pixel() {
        let black = [0, 0, 0, 255, 0, 0, 0, 255];
        let red = [128, 0, 0, 255, 0, 0, 0, 255];
        let second_pixel = [0, 0, 0, 255, 0, 255, 0, 255];
        assert_ne!(smart_hash(&black), smart_hash(&red));
        assert_ne!(smart_hash(&black), smart_hash(&second_pixel));
        let minor_change = [1, 1, 1, 0, 0, 0, 0, 0];
        assert_eq!(smart_hash(&black), smart_hash(&minor_change));
    }

    #[test]
    fn large_cache_evicts_oldest_entries_in_a_batch() {
        let cache = parking_lot::Mutex::new(
            (0..200)
                .map(|i| (i, i))
                .collect::<indexmap::IndexMap<_, _>>(),
        );
        let mut guard = cache.lock();
        enforce_cache_limit(&mut guard, 200);
        assert_eq!(guard.len(), 180);
        assert_eq!(guard.first().map(|(&key, _)| key), Some(20));
    }

    #[test]
    fn hash_deterministic() {
        let data = b"hello world";
        assert_eq!(fnv_hash_bytes(data), fnv_hash_bytes(data));
    }

    #[test]
    fn hash_different_inputs_differ() {
        assert_ne!(fnv_hash_bytes(b"hello"), fnv_hash_bytes(b"world"));
    }

    #[test]
    fn hash_empty_returns_offset_basis() {
        assert_eq!(fnv_hash_bytes(b""), 0xcbf29ce484222325);
    }

    #[test]
    fn hash_str_matches_bytes() {
        let s = "テスト";
        assert_eq!(fnv_hash_str(s), fnv_hash_bytes(s.as_bytes()));
    }

    #[test]
    fn hash_single_byte_avalanche() {
        let h1 = fnv_hash_bytes(b"a");
        let h2 = fnv_hash_bytes(b"b");
        assert_ne!(h1, h2);
        let diff_bits = (h1 ^ h2).count_ones();
        assert!(
            diff_bits > 8,
            "Expected significant avalanche, got {} bit differences",
            diff_bits
        );
    }

    #[test]
    fn hash_known_value() {
        // FNV-1a("") = offset basis
        // FNV-1a("a") should match the known reference value
        let h = fnv_hash_bytes(b"a");
        assert_eq!(h, 0xaf63dc4c8601ec8c);
    }
}
