//! Triple-buffered texture readback. Copies land in a mapped staging ring.
//! Completion is observed with `Maintain::Poll` only — the caller never blocks on `Maintain::Wait`.

use std::sync::mpsc;
use std::time::{Duration, Instant};

pub fn aligned_bytes_per_row(width: u32) -> u32 {
    let row = width.saturating_mul(4);
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    row.saturating_add(align - 1) / align * align
}

struct Slot {
    buffer: wgpu::Buffer,
    capacity: u64,
}

pub struct ReadbackRing {
    slots: [Option<Slot>; 3],
    cursor: usize,
}

impl ReadbackRing {
    pub fn new() -> Self {
        Self {
            slots: [None, None, None],
            cursor: 0,
        }
    }

    /// Copy `texture` into the next ring slot and poll until the bytes are mapped.
    pub fn read_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, String> {
        if width == 0 || height == 0 {
            return Err("readback size is zero".into());
        }
        let bpr = aligned_bytes_per_row(width);
        let bytes = (bpr as u64).saturating_mul(height as u64);
        let index = self.cursor;
        self.cursor = (self.cursor + 1) % 3;
        self.ensure_slot(device, index, bytes)?;

        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("nle-readback"),
        });
        {
            let slot = self.slots[index].as_ref().unwrap();
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &slot.buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(bpr),
                        rows_per_image: Some(height),
                    },
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
        queue.submit(Some(encoder.finish()));
        device.poll(wgpu::Maintain::Poll);
        if let Some(err) = pollster::block_on(device.pop_error_scope()) {
            return Err(format!("readback validation: {err}"));
        }

        let slot = self.slots[index].as_ref().unwrap();
        let (tx, rx) = mpsc::channel();
        slot.buffer
            .slice(0..bytes)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
        // Maintain::Poll only. map_async completes when the copy is done; queue-empty is not that signal.
        self.wait_mapped(device, &rx)?;
        let mapped = slot.buffer.slice(0..bytes).get_mapped_range();
        let tight = (width as usize).saturating_mul(4);
        let mut out = vec![0u8; tight.saturating_mul(height as usize)];
        for row in 0..height as usize {
            let src = row * bpr as usize;
            let dst = row * tight;
            out[dst..dst + tight].copy_from_slice(&mapped[src..src + tight]);
        }
        drop(mapped);
        slot.buffer.unmap();
        Ok(out)
    }

    fn ensure_slot(&mut self, device: &wgpu::Device, index: usize, bytes: u64) -> Result<(), String> {
        let fits = self.slots[index]
            .as_ref()
            .map(|slot| slot.capacity >= bytes)
            .unwrap_or(false);
        if fits {
            return Ok(());
        }
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nle-readback-slot"),
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        self.slots[index] = Some(Slot {
            buffer,
            capacity: bytes,
        });
        Ok(())
    }

    fn wait_mapped(
        &self,
        device: &wgpu::Device,
        rx: &mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    ) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            device.poll(wgpu::Maintain::Poll);
            match rx.try_recv() {
                Ok(Ok(())) => return Ok(()),
                Ok(Err(err)) => return Err(format!("map_async: {err}")),
                Err(mpsc::TryRecvError::Empty) => {
                    if Instant::now() >= deadline {
                        return Err(
                            "map_async did not complete under Maintain::Poll within 8s".into(),
                        );
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Err("map_async callback dropped".into())
                }
            }
        }
    }
}

impl Default for ReadbackRing {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_pitch_is_256_aligned_for_odd_widths() {
        assert_eq!(aligned_bytes_per_row(1366), 5632);
        assert_eq!(aligned_bytes_per_row(1920) % 256, 0);
        assert_eq!(aligned_bytes_per_row(1080), 4352);
        assert_eq!(1366 * 4, 5464);
        assert!(aligned_bytes_per_row(1366) >= 5464);
    }
}
