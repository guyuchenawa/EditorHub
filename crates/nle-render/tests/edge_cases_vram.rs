//! 4K / 8K GpuTexturePool pressure tests (CURSOR_04 / Task 4).

use nle_render::{GpuTexturePool, TextureDescriptor, TextureFormat};

fn desc(w: u32, h: u32) -> TextureDescriptor {
    TextureDescriptor {
        width: w,
        height: h,
        format: TextureFormat::Rgba8Unorm,
    }
}

#[test]
fn four_k_reuse_under_budget() {
    // 4K RGBA8 ≈ 31.64 MiB; 256 MiB budget holds ~8 frames.
    let mut pool = GpuTexturePool::new(256 * 1024 * 1024);
    let d = desc(3840, 2160);

    let mut ids = Vec::new();
    for _ in 0..6 {
        ids.push(pool.acquire(d));
    }
    for id in ids.drain(..) {
        assert!(pool.release(id));
    }
    // Re-acquire should hit free list.
    for _ in 0..6 {
        ids.push(pool.acquire(d));
    }
    let stats = pool.stats();
    assert!(stats.reused_hits >= 6, "expected reuse hits, got {stats:?}");
    assert!(stats.allocated_bytes <= stats.budget_bytes);
}

#[test]
fn eight_k_forces_eviction_of_idle_4k() {
    // Budget 160 MiB: three pooled 4K (~95 MiB) fit; one 8K (~126 MiB) forces eviction.
    let mut pool = GpuTexturePool::new(160 * 1024 * 1024);
    let d4 = desc(3840, 2160);
    let d8 = desc(7680, 4320);

    let a = pool.acquire(d4);
    let b = pool.acquire(d4);
    let c = pool.acquire(d4);
    assert!(pool.release(a));
    assert!(pool.release(b));
    assert!(pool.release(c));
    assert_eq!(pool.stats().pooled_textures, 3);

    let big = pool.acquire(d8);
    let after = pool.stats();
    assert!(
        after.evictions >= 1,
        "8K acquire must evict idle 4K textures: {after:?}"
    );
    assert!(after.allocated_bytes <= after.budget_bytes);
    assert!(pool.release(big));
}

#[test]
fn over_budget_active_textures_do_not_panic() {
    // Two simultaneous 8K (~253 MiB) exceed 160 MiB; pool may overshoot when nothing free to evict.
    let mut pool = GpuTexturePool::new(160 * 1024 * 1024);
    let d8 = desc(7680, 4320);
    let a = pool.acquire(d8);
    let b = pool.acquire(d8);
    let stats = pool.stats();
    assert_eq!(stats.active_textures, 2);
    assert!(pool.release(a));
    assert!(pool.release(b));
}
