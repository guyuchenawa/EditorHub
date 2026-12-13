//! 64-bit frame-state hash and dirty-rect metadata for static-frame skip and tile uploads.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirtyRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// FNV-1a 64-bit. Stable for the same byte string, no heap.
pub fn frame_state_hash(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for &byte in bytes {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[derive(Debug, Clone)]
pub struct FrameCache {
    last: Option<u64>,
    hits: u64,
    misses: u64,
}

impl Default for FrameCache {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameCache {
    pub fn new() -> Self {
        Self {
            last: None,
            hits: 0,
            misses: 0,
        }
    }

    /// Returns true when `hash` matches the previous frame and the GPU pass can be skipped.
    pub fn observe(&mut self, hash: u64) -> bool {
        if self.last == Some(hash) {
            self.hits += 1;
            true
        } else {
            self.last = Some(hash);
            self.misses += 1;
            false
        }
    }

    pub fn hits(&self) -> u64 {
        self.hits
    }

    pub fn misses(&self) -> u64 {
        self.misses
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_changes_when_a_byte_changes() {
        let mut cache = FrameCache::new();
        let a = frame_state_hash(&[1, 2, 3, 4]);
        let b = frame_state_hash(&[1, 2, 3, 5]);
        assert_ne!(a, b);
        assert!(!cache.observe(a));
        assert!(cache.observe(a));
        assert!(!cache.observe(b));
        assert_eq!(cache.hits(), 1);
    }
}
