use super::{Grid, scale::GridBlend};
use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use look::renderer::wgpu;
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    eye: [f32; 4],
    forward: [f32; 4],
    horizontal: [f32; 4],
    vertical: [f32; 4],
    viewport: [f32; 4],
    grid: [f32; 4],
    grid_spacing: [f32; 4],
    center: [f32; 4],
}

pub(super) struct GridView {
    pub eye: Vec3,
    pub forward: Vec3,
    pub horizontal: Vec3,
    pub vertical: Vec3,
    pub perspective: bool,
}

pub(super) struct Compositor {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    empty: wgpu::Texture,
}

impl Compositor {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewer composition"),
            source: wgpu::ShaderSource::Wgsl(include_str!("compositor.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewer composition"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment_main"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let layout = pipeline.get_bind_group_layout(0);
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("viewer camera and grid"),
            contents: bytemuck::bytes_of(&Frame::zeroed()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let empty = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("empty scene"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &[0; 4],
        );
        Self {
            pipeline,
            layout,
            uniform,
            empty,
        }
    }

    pub fn update(
        &self,
        queue: &wgpu::Queue,
        size: [u32; 2],
        view: &GridView,
        center: Vec3,
        radius: f32,
        grid: Grid,
        blend: GridBlend,
    ) {
        queue.write_buffer(
            &self.uniform,
            0,
            bytemuck::bytes_of(&Frame {
                eye: view.eye.extend(0.0).to_array(),
                forward: view.forward.extend(0.0).to_array(),
                horizontal: view.horizontal.extend(0.0).to_array(),
                vertical: view.vertical.extend(0.0).to_array(),
                viewport: [size[0] as f32, size[1] as f32, 0.0, 0.0],
                grid: [
                    grid.plane_axis(),
                    radius,
                    u32::from(view.perspective) as f32,
                    blend.amount,
                ],
                grid_spacing: [
                    blend.from.minor,
                    blend.from.major,
                    blend.to.minor,
                    blend.to.major,
                ],
                center: center.extend(0.0).to_array(),
            }),
        );
    }

    pub fn draw(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        model: Option<&wgpu::Texture>,
        selected: Option<&wgpu::TextureView>,
    ) {
        let image = model
            .unwrap_or(&self.empty)
            .create_view(&Default::default());
        let empty = self.empty.create_view(&Default::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewer composition inputs"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&image),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(selected.unwrap_or(&empty)),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("present model and floor grid"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
    }
}
