//! Draws the conductor screen off screen, with egui on the graphics card (no
//! window), and reads the picture back. A device of its own, so that the
//! window goes on undisturbed.

use eframe::egui_wgpu::{self, wgpu};
use egui::{pos2, Rect, Vec2};
use std::sync::mpsc;
use std::time::Duration;

/// A GPU, without a window.
pub fn gpu() -> Result<egui_wgpu::RenderState, String> {
    let setup =
        egui_wgpu::WgpuSetup::CreateNew(egui_wgpu::WgpuSetupCreateNew::without_display_handle());
    let instance = pollster::block_on(setup.new_instance());
    pollster::block_on(egui_wgpu::RenderState::create(
        &egui_wgpu::WgpuConfiguration {
            wgpu_setup: setup,
            ..Default::default()
        },
        &instance,
        None,
        egui_wgpu::RendererOptions::default(),
    ))
    .map_err(|e| format!("no graphics for the video: {e}"))
}

pub struct Render {
    rs: egui_wgpu::RenderState,
    ctx: egui::Context,
    renderer: egui_wgpu::Renderer,
    pub size: (u32, u32),
    texture: wgpu::Texture,
    buffer: wgpu::Buffer,
    padded: u32,
}

impl Render {
    pub fn new(rs: &egui_wgpu::RenderState, size: (u32, u32)) -> Self {
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let renderer =
            egui_wgpu::Renderer::new(&rs.device, format, egui_wgpu::RendererOptions::default());
        let texture = rs.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("maestro video"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = (size.0 * 4).div_ceil(align) * align;
        let buffer = rs.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("maestro video read-back"),
            size: u64::from(padded) * u64::from(size.1),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Render {
            rs: rs.clone(),
            ctx: egui::Context::default(),
            renderer,
            size,
            texture,
            buffer,
            padded,
        }
    }

    /// Draw `scene` and wait for the pixels (RGBA, `size`) into `out`.
    pub fn draw(&mut self, scene: &super::Scene, out: &mut Vec<u8>) -> Result<(), String> {
        let (w, h) = self.size;
        let rect = Rect::from_min_size(pos2(0.0, 0.0), Vec2::new(w as f32, h as f32));
        let input = egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        };
        let mut o = self.ctx.run_ui(input, |ui| {
            let painter = ui.ctx().layer_painter(egui::LayerId::background());
            super::paint(&painter, rect, scene);
        });
        let ppp = o.pixels_per_point;
        let mut delta = std::mem::take(&mut o.textures_delta);
        let prims = self.ctx.tessellate(o.shapes, ppp);
        let (device, queue) = (&self.rs.device, &self.rs.queue);
        for (id, deltas) in delta.set.drain() {
            for d in deltas {
                self.renderer.update_texture(device, queue, id, &d);
            }
        }
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [w, h],
            pixels_per_point: ppp,
        };
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("maestro video"),
        });
        let user = self
            .renderer
            .update_buffers(device, queue, &mut enc, &prims, &screen);
        let view = self
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        {
            let mut pass = enc
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("maestro video"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            self.renderer.render(&mut pass, &prims, &screen);
        }
        enc.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(user.into_iter().chain(std::iter::once(enc.finish())));
        for id in delta.free.drain() {
            self.renderer.free_texture(&id);
        }
        let (tx, rx) = mpsc::channel();
        self.buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        });
        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(format!("the video's picture: {e}")),
            Err(_) => return Err("the video's picture: the graphics card does not answer".into()),
        }
        let row = (w * 4) as usize;
        out.clear();
        {
            let slice = self.buffer.slice(..);
            let Ok(data) = slice.get_mapped_range() else {
                self.buffer.unmap();
                return Err("the video's picture: could not be read".into());
            };
            for r in data.chunks_exact(self.padded as usize).take(h as usize) {
                out.extend_from_slice(&r[..row]);
            }
        }
        self.buffer.unmap();
        Ok(())
    }
}
