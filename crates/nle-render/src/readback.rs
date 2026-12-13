//! Triple-buffered texture readback.
//! `read_texture` / `read_texture_into` wait for the copy that was just submitted.
//! `stage_readback` + `take_delayed_into` keep three copies in flight and return frame N-2.
//! Completion is observed with `Maintain::Poll` only.

use std::collections::VecDeque;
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

struct AsyncJob {
    slot: usize,
    width: u32,
    height: u32,
    bpr: u32,
    bytes: u64,
}

pub struct ReadbackRing {
    slots: [Option<Slot>; 3],
    cursor: usize,
    async_slots: [Option<Slot>; 3],
    async_cursor: usize,
    async_pending: VecDeque<AsyncJob>,
}

impl ReadbackRing {
    pub fn new() -> Self {
        Self {
            slots: [None, None, None],
            cursor: 0,
            async_slots: [None, None, None],
            async_cursor: 0,
            async_pending: VecDeque::new(),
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
        let mut out = Vec::new();
        self.read_texture_into(device, queue, texture, width, height, &mut out)?;
        Ok(out)
    }

    /// Same as [`Self::read_texture`], writing into `dst` so the caller can reuse the allocation.
    pub fn read_texture_into(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        width: u32,
        height: u32,
        dst: &mut Vec<u8>,
    ) -> Result<(), String> {
        if width == 0 || height == 0 {
            return Err("readback size is zero".into());
        }
        let bpr = aligned_bytes_per_row(width);
        let bytes = (bpr as u64).saturating_mul(height as u64);
        let index = self.cursor;
        self.cursor = (self.cursor + 1) % 3;
        Self::ensure_slot(&mut self.slots, device, index, bytes)?;
        let buffer = self.slots[index].as_ref().unwrap().buffer.clone();
        self.copy_texture(device, queue, texture, &buffer, width, height, bpr)?;
        self.map_slot_into(device, &buffer, width, height, bpr, bytes, dst)
    }

    /// Submit a copy and keep it in flight. Fails when three copies are already queued.
    pub fn stage_readback(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        if width == 0 || height == 0 {
            return Err("readback size is zero".into());
        }
        if self.async_pending.len() >= 3 {
            return Err("readback ring full; take the delayed frame first".into());
        }
        let bpr = aligned_bytes_per_row(width);
        let bytes = (bpr as u64).saturating_mul(height as u64);
        let index = self.async_cursor;
        self.async_cursor = (self.async_cursor + 1) % 3;
        Self::ensure_slot(&mut self.async_slots, device, index, bytes)?;
        let buffer = self.async_slots[index].as_ref().unwrap().buffer.clone();
        self.copy_texture(device, queue, texture, &buffer, width, height, bpr)?;
        self.async_pending.push_back(AsyncJob {
            slot: index,
            width,
            height,
            bpr,
            bytes,
        });
        Ok(())
    }

    /// Map the oldest in-flight copy once two newer copies have been staged (frame N-2).
    pub fn take_delayed_into(
        &mut self,
        device: &wgpu::Device,
        dst: &mut Vec<u8>,
    ) -> Result<Option<()>, String> {
        if self.async_pending.len() < 3 {
            return Ok(None);
        }
        let job = self.async_pending.pop_front().expect("pending len checked");
        let buffer = self.async_slots[job.slot].as_ref().unwrap().buffer.clone();
        self.map_slot_into(device, &buffer, job.width, job.height, job.bpr, job.bytes, dst)?;
        Ok(Some(()))
    }

    /// Pops the oldest in-flight copy even when fewer than three frames are queued.
    /// Export calls this until it returns `Ok(None)` to recover the last two frames.
    pub fn flush_delayed_into(
        &mut self,
        device: &wgpu::Device,
        dst: &mut Vec<u8>,
    ) -> Result<Option<()>, String> {
        let Some(job) = self.async_pending.pop_front() else {
            return Ok(None);
        };
        let buffer = self.async_slots[job.slot].as_ref().unwrap().buffer.clone();
        self.map_slot_into(device, &buffer, job.width, job.height, job.bpr, job.bytes, dst)?;
        Ok(Some(()))
    }

    fn copy_texture(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        buffer: &wgpu::Buffer,
        width: u32,
        height: u32,
        bpr: u32,
    ) -> Result<(), String> {
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("nle-readback"),
        });
        {
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer,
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
        Ok(())
    }

    fn map_slot_into(
        &self,
        device: &wgpu::Device,
        buffer: &wgpu::Buffer,
        width: u32,
        height: u32,
        bpr: u32,
        bytes: u64,
        dst: &mut Vec<u8>,
    ) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        buffer
            .slice(0..bytes)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
        self.wait_mapped(device, &rx)?;
        let mapped = buffer.slice(0..bytes).get_mapped_range();
        unpack_rgba(&mapped, width, height, bpr, dst);
        drop(mapped);
        buffer.unmap();
        Ok(())
    }

    fn ensure_slot(
        slots: &mut [Option<Slot>; 3],
        device: &wgpu::Device,
        index: usize,
        bytes: u64,
    ) -> Result<(), String> {
        let fits = slots[index]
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
        slots[index] = Some(Slot {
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

fn unpack_rgba(mapped: &[u8], width: u32, height: u32, bpr: u32, dst: &mut Vec<u8>) {
    let tight = (width as usize).saturating_mul(4);
    let rows = height as usize;
    dst.resize(tight.saturating_mul(rows), 0);
    for row in 0..rows {
        let src = row * bpr as usize;
        let dest = row * tight;
        dst[dest..dest + tight].copy_from_slice(&mapped[src..src + tight]);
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
