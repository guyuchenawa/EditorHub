//! CURSOR_03 VRAM pool stress: 4K/8K allocations stay inside the budget and reuse.

use nle_render::{GpuTexturePool, TextureDescriptor, TextureFormat};

#[test]
fn tight_budget_holds_for_five_hundred_4k_8k_cycles() {
    let mut pool = GpuTexturePool::new(256 * 1024 * 1024);
    let four_k = TextureDescriptor {
        width: 3840,
        height: 2160,
        format: TextureFormat::Rgba8Unorm,
    };
    let eight_k = TextureDescriptor {
        width: 7680,
        height: 4320,
        format: TextureFormat::Rgba8Unorm,
    };
    for cycle in 0..500 {
        let id4 = pool.acquire(four_k);
        let stats = pool.stats();
        assert!(stats.allocated_bytes <= stats.budget_bytes, "cycle {cycle} 4k");
        assert!(pool.release(id4));
        assert!(pool.stats().allocated_bytes <= pool.stats().budget_bytes);
        if cycle % 5 == 0 {
            let id8 = pool.acquire(eight_k);
            assert!(pool.stats().allocated_bytes <= pool.stats().budget_bytes);
            assert!(pool.release(id8));
            assert!(pool.stats().allocated_bytes <= pool.stats().budget_bytes);
        }
    }
    let stats = pool.stats();
    assert!(stats.reuse_ratio() >= 0.90, "reuse {}", stats.reuse_ratio());
}
