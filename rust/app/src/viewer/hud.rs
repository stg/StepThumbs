#![allow(unsafe_op_in_unsafe_fn)]

use bytemuck::{Pod, Zeroable};
use glam::Vec2;
use look::renderer::wgpu;
use std::{
    collections::{BTreeSet, HashMap},
    mem,
    ptr::null_mut,
};
use wgpu::util::DeviceExt;
use windows_sys::Win32::Graphics::Gdi::*;

pub(super) type Color = [f32; 4];
pub(super) const BLUE: Color = [0.0, 0.1878, 0.6584, 1.0];
pub(super) const TEXT: Color = [0.92, 0.95, 0.98, 1.0];
pub(super) const MUTED: Color = [0.53, 0.60, 0.70, 1.0];
pub(super) const CARD: Color = [0.013, 0.018, 0.027, 0.84];

#[derive(Clone, Copy, Default)]
pub(super) struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(self, p: Vec2) -> bool {
        p.x >= self.x && p.x < self.x + self.w && p.y >= self.y && p.y < self.y + self.h
    }

    pub fn center(self) -> Vec2 {
        Vec2::new(self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Vertex {
    position: [f32; 2],
    local: [f32; 2],
    half_size: [f32; 2],
    uv: [f32; 2],
    color: Color,
    kind: [f32; 2],
}

#[derive(Clone, Copy)]
struct Glyph {
    advance: f32,
    uv: [f32; 4],
}

pub(super) struct Hud {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    font: wgpu::TextureView,
    glyphs: HashMap<char, Glyph>,
    sampler: wgpu::Sampler,
    viewport: wgpu::Buffer,
    vertices: wgpu::Buffer,
    scale: f32,
}

impl Hud {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        scale: f32,
    ) -> anyhow::Result<Self> {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("StepThumbs viewer controls"),
            source: wgpu::ShaderSource::Wgsl(include_str!("hud.wgsl").into()),
        });
        const ATTRIBUTES: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
            0 => Float32x2, 1 => Float32x2, 2 => Float32x2,
            3 => Float32x2, 4 => Float32x4, 5 => Float32x2
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("StepThumbs viewer controls"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &ATTRIBUTES,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let layout = pipeline.get_bind_group_layout(0);
        let (font, glyphs) = unsafe { atlas(device, queue, scale, std::iter::empty())? };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let viewport = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewer HUD viewport"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let vertices = vertex_buffer(device, 4096);
        Ok(Self {
            pipeline,
            layout,
            font,
            glyphs,
            sampler,
            viewport,
            vertices,
            scale,
        })
    }

    pub fn update_font(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scale: f32,
        names: impl Iterator<Item = char>,
    ) -> anyhow::Result<()> {
        (self.font, self.glyphs) = unsafe { atlas(device, queue, scale, names)? };
        self.scale = scale;
        Ok(())
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    pub fn canvas(&self) -> Canvas<'_> {
        Canvas {
            vertices: Vec::new(),
            scale: self.scale,
            glyphs: &self.glyphs,
            opacity: 1.0,
        }
    }

    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: [u32; 2],
        vertices: &[Vertex],
    ) {
        if vertices.is_empty() {
            return;
        }
        let bytes = bytemuck::cast_slice(vertices);
        if self.vertices.size() < bytes.len() as u64 {
            self.vertices = vertex_buffer(device, (bytes.len() as u64).next_power_of_two());
        }
        queue.write_buffer(&self.vertices, 0, bytes);
        queue.write_buffer(
            &self.viewport,
            0,
            bytemuck::bytes_of(&[size[0] as f32, size[1] as f32, 0.0, 0.0]),
        );
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewer HUD inputs"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.viewport.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.font),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("viewer HUD"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.draw(0..vertices.len() as u32, 0..1);
    }
}

fn vertex_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("viewer HUD vertices"),
        size,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

pub(super) struct Canvas<'a> {
    pub vertices: Vec<Vertex>,
    pub opacity: f32,
    scale: f32,
    glyphs: &'a HashMap<char, Glyph>,
}

impl Canvas<'_> {
    fn quad(&mut self, rect: Rect, radius: f32, color: Color, rotation: f32, glyph: Option<Glyph>) {
        let center = rect.center() * self.scale;
        let half = Vec2::new(rect.w, rect.h) * (0.5 * self.scale);
        let padding = if glyph.is_none() { 1.0 } else { 0.0 };
        let (sin, cos) = rotation.sin_cos();
        let mut color = color;
        color[3] *= self.opacity;
        let uv = glyph.map_or([0.0; 4], |g| g.uv);
        for corner in [0, 1, 2, 2, 1, 3] {
            let u = (corner % 2) as f32;
            let v = (corner / 2) as f32;
            let local = (Vec2::new(u, v) * 2.0 - 1.0) * (half + padding);
            self.vertices.push(Vertex {
                position: (center
                    + Vec2::new(cos * local.x - sin * local.y, sin * local.x + cos * local.y))
                .to_array(),
                local: local.to_array(),
                half_size: half.to_array(),
                uv: [uv[0] + (uv[2] - uv[0]) * u, uv[1] + (uv[3] - uv[1]) * v],
                color,
                kind: [radius * self.scale, glyph.is_some() as u32 as f32],
            });
        }
    }

    pub fn rect(&mut self, rect: Rect, radius: f32, color: Color) {
        if rect.w > 0.0 && rect.h > 0.0 {
            self.quad(rect, radius, color, 0.0, None);
        }
    }

    pub fn line(&mut self, a: Vec2, b: Vec2, width: f32, color: Color) {
        let center = (a + b) * 0.5;
        let length = a.distance(b) + width;
        let delta = b - a;
        self.quad(
            Rect::new(
                center.x - length * 0.5,
                center.y - width * 0.5,
                length,
                width,
            ),
            width * 0.5,
            color,
            delta.y.atan2(delta.x),
            None,
        );
    }

    pub fn circle(&mut self, center: Vec2, radius: f32, color: Color) {
        self.rect(
            Rect::new(
                center.x - radius,
                center.y - radius,
                radius * 2.0,
                radius * 2.0,
            ),
            radius,
            color,
        );
    }

    pub fn card(&mut self, rect: Rect) {
        self.rect(
            Rect::new(rect.x, rect.y + 3.0, rect.w, rect.h),
            15.0,
            [0.0, 0.0, 0.0, 0.12],
        );
        self.rect(rect, 14.0, [0.13, 0.16, 0.21, 0.20]);
        self.rect(
            Rect::new(rect.x + 0.7, rect.y + 0.7, rect.w - 1.4, rect.h - 1.4),
            13.3,
            CARD,
        );
    }

    pub fn text_width(&self, label: &str) -> f32 {
        label.chars().map(|c| self.glyph(c).advance).sum()
    }

    fn glyph(&self, c: char) -> Glyph {
        self.glyphs.get(&c).copied().unwrap_or(self.glyphs[&'?'])
    }

    pub fn text(&mut self, mut x: f32, y: f32, label: &str, color: Color) {
        for c in label.chars() {
            let glyph = self.glyph(c);
            if c != ' ' {
                self.quad(
                    Rect::new(x, y, glyph.advance + 1.0, 18.0),
                    0.0,
                    color,
                    0.0,
                    Some(glyph),
                );
            }
            x += glyph.advance;
        }
    }

    pub fn ellipsis(&self, label: &str, width: f32) -> String {
        if self.text_width(label) <= width {
            return label.into();
        }
        let mut remaining = width - self.glyph('…').advance;
        let mut short = String::new();
        for c in label.chars() {
            remaining -= self.glyph(c).advance;
            if remaining < 0.0 {
                break;
            }
            short.push(c);
        }
        short.push('…');
        short
    }
}

unsafe fn atlas(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scale: f32,
    extra: impl Iterator<Item = char>,
) -> anyhow::Result<(wgpu::TextureView, HashMap<char, Glyph>)> {
    let characters: BTreeSet<_> = (' '..='~')
        .chain(['µ', '·', '…'])
        .chain(extra.filter(|c| !c.is_control()).take(512))
        .collect();
    let height = (18.0 * scale).ceil() as i32;
    let tile = height * 2;
    let w = tile * 16;
    let h = tile * characters.len().div_ceil(16) as i32;
    let mut info: BITMAPINFO = mem::zeroed();
    info.bmiHeader.biSize = mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = w;
    info.bmiHeader.biHeight = -h;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    let dc = CreateCompatibleDC(null_mut());
    anyhow::ensure!(!dc.is_null(), "could not rasterize viewer text");
    let mut bits = null_mut();
    let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if bitmap.is_null() || bits.is_null() {
        DeleteDC(dc);
        anyhow::bail!("could not allocate the viewer font atlas");
    }
    let old_bitmap = SelectObject(dc, bitmap);
    let font = CreateFontW(
        -(13.0 * scale).round() as i32,
        0,
        0,
        0,
        450,
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        0,
        0,
        ANTIALIASED_QUALITY as u32,
        0,
        crate::common::wide("Segoe UI").as_ptr(),
    );
    let previous_font = SelectObject(dc, font);
    SetTextColor(dc, 0xffffff);
    SetBkMode(dc, TRANSPARENT as i32);
    let pixels = std::slice::from_raw_parts_mut(bits.cast::<u8>(), (w * h * 4) as usize);
    pixels.fill(0);
    let mut glyphs = HashMap::with_capacity(characters.len());
    for (i, c) in characters.into_iter().enumerate() {
        let x = i as i32 % 16 * tile + 1;
        let y = i as i32 / 16 * tile + 1;
        let mut glyph = [0u16; 2];
        let text = c.encode_utf16(&mut glyph);
        let mut size: windows_sys::Win32::Foundation::SIZE = mem::zeroed();
        GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &mut size);
        TextOutW(dc, x, y, text.as_ptr(), text.len() as i32);
        glyphs.insert(
            c,
            Glyph {
                advance: size.cx as f32 / scale,
                uv: [
                    x as f32 / w as f32,
                    y as f32 / h as f32,
                    (x + size.cx + 1) as f32 / w as f32,
                    (y + height) as f32 / h as f32,
                ],
            },
        );
    }
    GdiFlush();
    let alpha = pixels.chunks_exact(4).map(|p| p[2]).collect::<Vec<_>>();
    SelectObject(dc, previous_font);
    SelectObject(dc, old_bitmap);
    DeleteObject(font);
    DeleteObject(bitmap);
    DeleteDC(dc);
    let font = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("viewer text atlas"),
            size: wgpu::Extent3d {
                width: w as u32,
                height: h as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &alpha,
    );
    Ok((font.create_view(&Default::default()), glyphs))
}
