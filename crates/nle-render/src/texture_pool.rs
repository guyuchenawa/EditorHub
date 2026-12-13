//! 4K/8K VRAM-budgeted GPU Texture Pool with bucketed free-list reuse and LRU eviction.
//!
//! Designed for zero per-frame GPU texture allocation churn during multi-track 4K/8K playback.
//! Buckets are keyed by `(width, height, format, usage)`.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

/// Sampled + render target + copy. Used by the GPU pool for ping-pong targets.
pub const TEXTURE_USAGE_TARGET: u32 = 1 | 2 | 4 | 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextureFormat {
    Rgba8Unorm,
    Rgba16Float,
    R8Unorm,
    Rg8Unorm,
    /// P010 luma. 10 bits live in the high bits of the uint16; unorm16 ≈ code/1023.
    R16Unorm,
    /// P010 interleaved chroma (NV12). Same high-bit packing as [`Self::R16Unorm`].
    Rg16Unorm,
}

impl TextureFormat {
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgba8Unorm => 4,
            Self::Rgba16Float => 8,
            Self::R8Unorm => 1,
            Self::Rg8Unorm => 2,
            Self::R16Unorm => 2,
            Self::Rg16Unorm => 4,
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
    pub active_bytes: usize,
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

    pub fn hit_rate(&self) -> f32 {
        self.reuse_ratio()
    }

    pub fn active_vram_mb(&self) -> f32 {
        self.active_bytes as f32 / (1024.0 * 1024.0)
    }
}

/// Alias used by the GPU engine stats surface.
pub type PoolStats = TexturePoolStats;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct PoolBucketKey {
    desc: TextureDescriptor,
    usage: u32,
}

struct PooledEntry {
    id: PooledTextureId,
    desc: TextureDescriptor,
    usage: u32,
    bytes: usize,
    in_use: bool,
}

/// Deterministic 4K/8K GPU texture pool manager backed by descriptor buckets + LRU eviction.
pub struct GpuTexturePool {
    budget_bytes: usize,
    allocated_bytes: usize,
    next_id: u64,
    entries: HashMap<PooledTextureId, PooledEntry>,
    free_buckets: HashMap<PoolBucketKey, VecDeque<PooledTextureId>>,
    lru_free_order: VecDeque<PooledTextureId>,
    fresh_allocs: u64,
    reused_hits: u64,
    evictions: u64,
    destroyed: Vec<PooledTextureId>,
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
            destroyed: Vec::new(),
        }
    }

    /// Updates the VRAM budget live and evicts free pooled textures if currently over budget.
    pub fn set_budget_bytes(&mut self, budget_bytes: usize) {
        self.budget_bytes = budget_bytes.max(16 * 1024 * 1024);
        self.evict_until_fits(0);
    }

    /// Acquires a texture matching `desc`, reusing a free pooled allocation whenever possible.
    pub fn acquire(&mut self, desc: TextureDescriptor) -> PooledTextureId {
        self.acquire_with_usage(desc, 0)
    }

    /// Same as [`Self::acquire`], but the free-list bucket also includes `usage` bits.
    pub fn acquire_with_usage(&mut self, desc: TextureDescriptor, usage: u32) -> PooledTextureId {
        let key = PoolBucketKey { desc, usage };
        if let Some(bucket) = self.free_buckets.get_mut(&key) {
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
                usage,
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
        let key = PoolBucketKey {
            desc: entry.desc,
            usage: entry.usage,
        };
        self.free_buckets.entry(key).or_default().push_back(id);
        self.lru_free_order.push_back(id);
        true
    }

    /// Drops every texture that is not currently checked out.
    /// Used when the scene size changes so a new resolution does not rotate through
    /// leftovers of the same dimensions (4K blur targets are 1920x1080).
    pub fn evict_all_free(&mut self) {
        let free: Vec<PooledTextureId> = self.lru_free_order.iter().copied().collect();
        self.lru_free_order.clear();
        for id in free {
            let Some(victim) = self.entries.get(&id) else {
                continue;
            };
            if victim.in_use {
                continue;
            }
            let key = PoolBucketKey {
                desc: victim.desc,
                usage: victim.usage,
            };
            if let Some(victim) = self.entries.remove(&id) {
                if let Some(bucket) = self.free_buckets.get_mut(&key) {
                    bucket.retain(|&other| other != victim.id);
                }
                self.allocated_bytes = self.allocated_bytes.saturating_sub(victim.bytes);
                self.evictions += 1;
                self.destroyed.push(victim.id);
            }
        }
    }

    /// Ids removed by LRU eviction since the previous drain. The GPU pool drops those textures.
    pub fn drain_destroyed(&mut self) -> Vec<PooledTextureId> {
        std::mem::take(&mut self.destroyed)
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
                let key = PoolBucketKey {
                    desc: victim.desc,
                    usage: victim.usage,
                };
                if let Some(bucket) = self.free_buckets.get_mut(&key) {
                    bucket.retain(|&x| x != victim.id);
                }
                self.allocated_bytes = self.allocated_bytes.saturating_sub(victim.bytes);
                self.evictions += 1;
                self.destroyed.push(victim.id);
            }
        }
    }

    pub fn stats(&self) -> TexturePoolStats {
        let active_bytes = self
            .entries
            .values()
            .filter(|e| e.in_use)
            .map(|e| e.bytes)
            .sum();
        let active = self.entries.values().filter(|e| e.in_use).count();
        let pooled = self.entries.len().saturating_sub(active);
        TexturePoolStats {
            budget_bytes: self.budget_bytes,
            allocated_bytes: self.allocated_bytes,
            active_bytes,
            active_textures: active,
            pooled_textures: pooled,
            fresh_allocs: self.fresh_allocs,
            reused_hits: self.reused_hits,
            evictions: self.evictions,
        }
    }
}

fn wgpu_usage(bits: u32) -> wgpu::TextureUsages {
    let mut usage = wgpu::TextureUsages::empty();
    if bits & 1 != 0 {
        usage |= wgpu::TextureUsages::TEXTURE_BINDING;
    }
    if bits & 2 != 0 {
        usage |= wgpu::TextureUsages::RENDER_ATTACHMENT;
    }
    if bits & 4 != 0 {
        usage |= wgpu::TextureUsages::COPY_SRC;
    }
    if bits & 8 != 0 {
        usage |= wgpu::TextureUsages::COPY_DST;
    }
    if bits & 16 != 0 {
        usage |= wgpu::TextureUsages::STORAGE_BINDING;
    }
    if usage.is_empty() {
        usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
    }
    usage
}

fn wgpu_format(format: TextureFormat) -> wgpu::TextureFormat {
    match format {
        TextureFormat::Rgba8Unorm => wgpu::TextureFormat::Rgba8Unorm,
        TextureFormat::Rgba16Float => wgpu::TextureFormat::Rgba16Float,
        TextureFormat::R8Unorm => wgpu::TextureFormat::R8Unorm,
        TextureFormat::Rg8Unorm => wgpu::TextureFormat::Rg8Unorm,
        TextureFormat::R16Unorm => wgpu::TextureFormat::R16Unorm,
        TextureFormat::Rg16Unorm => wgpu::TextureFormat::Rg16Unorm,
    }
}

struct GpuSlot {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

/// Logical [`GpuTexturePool`] plus real `wgpu` textures created only on a bucket miss.
pub struct WgpuTexturePool {
    inner: GpuTexturePool,
    device: Arc<wgpu::Device>,
    slots: HashMap<PooledTextureId, GpuSlot>,
    gpu_creates: u64,
}

impl WgpuTexturePool {
    pub fn new(device: Arc<wgpu::Device>, budget_bytes: usize) -> Self {
        Self {
            inner: GpuTexturePool::new(budget_bytes),
            device,
            slots: HashMap::new(),
            gpu_creates: 0,
        }
    }

    pub fn set_budget_bytes(&mut self, budget_bytes: usize) {
        self.inner.set_budget_bytes(budget_bytes);
        self.drop_destroyed();
    }

    pub fn evict_all_free(&mut self) {
        self.inner.evict_all_free();
        self.drop_destroyed();
    }

    pub fn acquire(&mut self, desc: TextureDescriptor, usage: u32) -> PooledTextureId {
        let before = self.inner.stats().fresh_allocs;
        let id = self.inner.acquire_with_usage(desc, usage);
        self.drop_destroyed();
        if self.inner.stats().fresh_allocs != before || !self.slots.contains_key(&id) {
            self.alloc_gpu(id, desc, usage);
        }
        id
    }

    pub fn release(&mut self, id: PooledTextureId) -> bool {
        self.inner.release(id)
    }

    pub fn view(&self, id: PooledTextureId) -> &wgpu::TextureView {
        &self.slots[&id].view
    }

    pub fn texture(&self, id: PooledTextureId) -> &wgpu::Texture {
        &self.slots[&id].texture
    }

    pub fn stats(&self) -> PoolStats {
        self.inner.stats()
    }

    pub fn gpu_creates(&self) -> u64 {
        self.gpu_creates
    }

    fn drop_destroyed(&mut self) {
        for id in self.inner.drain_destroyed() {
            self.slots.remove(&id);
        }
    }

    fn alloc_gpu(&mut self, id: PooledTextureId, desc: TextureDescriptor, usage: u32) {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nle-pool"),
            size: wgpu::Extent3d {
                width: desc.width.max(1),
                height: desc.height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu_format(desc.format),
            usage: wgpu_usage(usage),
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.slots.insert(id, GpuSlot { texture, view });
        self.gpu_creates += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuses_4k_textures_and_evicts_lru_under_8k_vram_pressure() {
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
        assert_eq!(t1, t2);
        assert_eq!(pool.stats().reused_hits, 1);
        assert_eq!(pool.stats().fresh_allocs, 1);
        assert!(pool.release(t2));

        let a = pool.acquire(desc_4k);
        let b = pool.acquire(desc_4k);
        pool.release(a);
        pool.release(b);

        let big = pool.acquire(desc_8k);
        let st = pool.stats();
        assert!(st.evictions >= 1);
        assert!(st.allocated_bytes <= st.budget_bytes);
        assert!(pool.release(big));
    }

    #[test]
    fn usage_bits_do_not_share_buckets() {
        let mut pool = GpuTexturePool::new(64 * 1024 * 1024);
        let desc = TextureDescriptor {
            width: 64,
            height: 64,
            format: TextureFormat::Rgba8Unorm,
        };
        let a = pool.acquire_with_usage(desc, 0);
        pool.release(a);
        let b = pool.acquire_with_usage(desc, TEXTURE_USAGE_TARGET);
        assert_ne!(a, b);
        assert_eq!(pool.stats().fresh_allocs, 2);
    }
}
