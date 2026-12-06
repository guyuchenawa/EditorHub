//! 4K/8K VRAM-budgeted GPU Texture Pool with bucketed free-list reuse and LRU eviction.
//!
//! Designed for zero per-frame GPU texture allocation churn during multi-track 4K/8K playback.

use std::collections::{HashMap, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextureFormat {
    Rgba8Unorm,
    Rgba16Float,
}

impl TextureFormat {
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgba8Unorm => 4,
            Self::Rgba16Float => 8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextureDescriptor {
    pub width: u32,
    pub height: u32,
    pub format: TextureFormat,
}

impl TextureDescriptor {
    pub fn byte_size(self) -> usize {
        (self.width as usize)
            .saturating_mul(self.height as usize)
            .saturating_mul(self.format.bytes_per_pixel())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PooledTextureId(pub u64);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TexturePoolStats {
    pub budget_bytes: usize,
    pub allocated_bytes: usize,
    pub active_textures: usize,
    pub pooled_textures: usize,
    pub fresh_allocs: u64,
    pub reused_hits: u64,
    pub evictions: u64,
}

impl TexturePoolStats {
    pub fn reuse_ratio(&self) -> f32 {
        let total = self.fresh_allocs + self.reused_hits;
        if total == 0 {
            0.0
        } else {
            (self.reused_hits as f32) / (total as f32)
        }
    }
}

struct PooledEntry {
    id: PooledTextureId,
    desc: TextureDescriptor,
    bytes: usize,
    in_use: bool,
}

/// Deterministic 4K/8K GPU texture pool manager backed by descriptor buckets + LRU eviction.
pub struct GpuTexturePool {
    budget_bytes: usize,
    allocated_bytes: usize,
    next_id: u64,
    entries: HashMap<PooledTextureId, PooledEntry>,
    free_buckets: HashMap<TextureDescriptor, VecDeque<PooledTextureId>>,
    lru_free_order: VecDeque<PooledTextureId>,
    fresh_allocs: u64,
    reused_hits: u64,
    evictions: u64,
}

impl GpuTexturePool {
    /// Creates a new texture pool capped at `budget_bytes` (e.g. 512 MiB for 4K/8K editing).
    pub fn new(budget_bytes: usize) -> Self {
        Self {
            budget_bytes: budget_bytes.max(16 * 1024 * 1024),
            allocated_bytes: 0,
            next_id: 1,
            entries: HashMap::new(),
            free_buckets: HashMap::new(),
            lru_free_order: VecDeque::new(),
            fresh_allocs: 0,
            reused_hits: 0,
            evictions: 0,
        }
    }

    /// Updates the VRAM budget live and evicts free pooled textures if currently over budget.
    pub fn set_budget_bytes(&mut self, budget_bytes: usize) {
        self.budget_bytes = budget_bytes.max(16 * 1024 * 1024);
        self.evict_until_fits(0);
    }

    /// Acquires a texture matching `desc`, reusing a free pooled allocation whenever possible.
    pub fn acquire(&mut self, desc: TextureDescriptor) -> PooledTextureId {
        if let Some(bucket) = self.free_buckets.get_mut(&desc) {
            while let Some(id) = bucket.pop_front() {
                if let Some(entry) = self.entries.get_mut(&id) {
                    if !entry.in_use {
                        entry.in_use = true;
                        self.lru_free_order.retain(|&x| x != id);
                        self.reused_hits += 1;
                        return id;
                    }
                }
            }
        }

        let needed = desc.byte_size();
        self.evict_until_fits(needed);

        let id = PooledTextureId(self.next_id);
        self.next_id += 1;
        self.entries.insert(
            id,
            PooledEntry {
                id,
                desc,
                bytes: needed,
                in_use: true,
            },
        );
        self.allocated_bytes = self.allocated_bytes.saturating_add(needed);
        self.fresh_allocs += 1;
        id
    }

    /// Returns a texture to the free bucket for instant reuse on subsequent frames.
    pub fn release(&mut self, id: PooledTextureId) -> bool {
        let Some(entry) = self.entries.get_mut(&id) else {
            return false;
        };
        if !entry.in_use {
            return false;
        }
        entry.in_use = false;
        let desc = entry.desc;
        self.free_buckets.entry(desc).or_default().push_back(id);
        self.lru_free_order.push_back(id);
        true
    }

    fn evict_until_fits(&mut self, needed_bytes: usize) {
        while self.allocated_bytes.saturating_add(needed_bytes) > self.budget_bytes {
            let Some(victim_id) = self.lru_free_order.pop_front() else {
                break;
            };
            if let Some(victim) = self.entries.get(&victim_id) {
                if victim.in_use {
                    continue;
                }
            }
            if let Some(victim) = self.entries.remove(&victim_id) {
                if let Some(bucket) = self.free_buckets.get_mut(&victim.desc) {
                    bucket.retain(|&x| x != victim.id);
                }
                self.allocated_bytes = self.allocated_bytes.saturating_sub(victim.bytes);
                self.evictions += 1;
            }
        }
    }

    pub fn stats(&self) -> TexturePoolStats {
        let active = self.entries.values().filter(|e| e.in_use).count();
        let pooled = self.entries.len().saturating_sub(active);
        TexturePoolStats {
            budget_bytes: self.budget_bytes,
            allocated_bytes: self.allocated_bytes,
            active_textures: active,
            pooled_textures: pooled,
            fresh_allocs: self.fresh_allocs,
            reused_hits: self.reused_hits,
            evictions: self.evictions,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuses_4k_textures_and_evicts_lru_under_8k_vram_pressure() {
        // 4K RGBA8 = 3840 * 2160 * 4 = 33,177,600 B (~31.64 MiB)
        // 8K RGBA8 = 7680 * 4320 * 4 = 132,710,400 B (~126.56 MiB)
        // Budget = 160 MiB -> can hold one 8K OR four 4K frames, forcing eviction on pressure.
        let mut pool = GpuTexturePool::new(160 * 1024 * 1024);
        let desc_4k = TextureDescriptor {
            width: 3840,
            height: 2160,
            format: TextureFormat::Rgba8Unorm,
        };
        let desc_8k = TextureDescriptor {
            width: 7680,
            height: 4320,
            format: TextureFormat::Rgba8Unorm,
        };

        let t1 = pool.acquire(desc_4k);
        assert!(pool.release(t1));
        let t2 = pool.acquire(desc_4k);
        assert_eq!(t1, t2); // Exact zero-alloc reuse!
        assert_eq!(pool.stats().reused_hits, 1);
        assert_eq!(pool.stats().fresh_allocs, 1);
        assert!(pool.release(t2));

        // Acquire two more 4K frames and release them
        let a = pool.acquire(desc_4k);
        let b = pool.acquire(desc_4k);
        pool.release(a);
        pool.release(b);

        // Acquiring an 8K frame (~126.6 MiB) must evict idle 4K frames to stay within 160 MiB
        let big = pool.acquire(desc_8k);
        let st = pool.stats();
        assert!(st.evictions >= 1);
        assert!(st.allocated_bytes <= st.budget_bytes);
        assert!(pool.release(big));
    }
}
