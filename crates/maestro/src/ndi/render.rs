//! Draws the conductor screen off screen, with egui on the GPU (no window),
//! and reads the picture back. The same `mae_view::paint` as the monitor.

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
    .map_err(|e| format!("no graphics for NDI: {e}"))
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
            label: Some("maestro ndi"),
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
            label: Some("maestro ndi read-back"),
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
    pub fn draw(&mut self, scene: &mae_view::Scene, out: &mut Vec<u8>) -> Result<(), String> {
        let (w, h) = self.size;
        let rect = Rect::from_min_size(pos2(0.0, 0.0), Vec2::new(w as f32, h as f32));
        let input = egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        };
        let mut o = self.ctx.run_ui(input, |ui| {
            let painter = ui.ctx().layer_painter(egui::LayerId::background());
            mae_view::paint(&painter, rect, scene);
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
            label: Some("maestro ndi"),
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
                    label: Some("maestro ndi"),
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
            timeout: Some(Duration::from_secs(2)),
        });
        match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(format!("NDI picture: {e}")),
            Err(_) => return Err("NDI picture: the graphics card does not answer".into()),
        }
        let row = (w * 4) as usize;
        out.clear();
        {
            let slice = self.buffer.slice(..);
            let Ok(data) = slice.get_mapped_range() else {
                self.buffer.unmap();
                return Err("NDI picture: could not be read".into());
            };
            for r in data.chunks_exact(self.padded as usize).take(h as usize) {
                out.extend_from_slice(&r[..row]);
            }
        }
        self.buffer.unmap();
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use mae_core::ipc::NDI_SIZES;

    /// Every size draws the whole picture, in its shape (4:3 to 16:9).
    #[test]
    fn every_size_draws() {
        let g = gpu().unwrap();
        let scene = mae_view::text("Welcome");
        let mut px = Vec::new();
        for (w, h) in NDI_SIZES.into_iter().chain([(1000, 562), (720, 1280)]) {
            let mut r = Render::new(&g, (w, h));
            r.draw(&scene, &mut px).unwrap();
            assert_eq!(px.len(), (w * h * 4) as usize, "{w}×{h}");
            if let Some(dir) = std::env::var_os("MAESTRO_SHOTS") {
                let img = image::RgbaImage::from_raw(w, h, px.clone()).unwrap();
                img.save(std::path::Path::new(&dir).join(format!("ndi-text-{w}x{h}.png")))
                    .unwrap();
            }
            // White text on black, roughly in the middle, in every shape.
            let lit: Vec<(u32, u32)> = (0..h)
                .flat_map(|y| (0..w).map(move |x| (x, y)))
                .filter(|(x, y)| px[((y * w + x) * 4) as usize] > 128)
                .collect();
            assert!(
                lit.len() as u32 > w * h / 400,
                "{w}×{h}: hardly anything drawn"
            );
            let mid =
                |v: &dyn Fn(&(u32, u32)) -> u32| lit.iter().map(v).sum::<u32>() / lit.len() as u32;
            let (cx, cy) = (mid(&|p| p.0), mid(&|p| p.1));
            assert!(
                cx.abs_diff(w / 2) < w / 8 && cy.abs_diff(h / 2) < h / 8,
                "{w}×{h}: text at {cx},{cy}"
            );
            assert_eq!(px[3], 255, "opaque");
        }
        // Frame after frame of big text stays quick (once, it filled the glyph
        // atlas anew every frame and took seconds).
        let mut r = Render::new(&g, (1920, 1080));
        let long = mae_view::text("Thank you!\nPlease welcome our special guest");
        r.draw(&long, &mut px).unwrap();
        let mut worst = 0f64;
        for _ in 0..30 {
            let t = std::time::Instant::now();
            r.draw(&long, &mut px).unwrap();
            worst = worst.max(t.elapsed().as_secs_f64());
        }
        assert!(worst < 0.1, "a frame took {:.0} ms", worst * 1000.0);
        if let Some(dir) = std::env::var_os("MAESTRO_SHOTS") {
            let mut r = Render::new(&g, (1024, 768));
            let mut show = mae_core::Show::default();
            let song = mae_core::show::Song {
                id: 1,
                title: "Midnight Train".into(),
                bars: 16,
                ..Default::default()
            };
            show.songs.push(song.clone());
            let t = mae_core::tempo::Timeline::new(&song);
            r.draw(&mae_view::scene(&song, &t, show.screen, 5.1), &mut px)
                .unwrap();
            let img = image::RgbaImage::from_raw(1024, 768, px.clone()).unwrap();
            img.save(std::path::Path::new(&dir).join("ndi-1024x768.png"))
                .unwrap();
        }
    }
}
