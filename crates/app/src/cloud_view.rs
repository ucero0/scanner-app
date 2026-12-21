//! Draws a point cloud with the graphics card.

use bytemuck::{Pod, Zeroable};
use eframe::egui_wgpu::{CallbackResources, CallbackTrait, RenderState, ScreenDescriptor, wgpu};
use eframe::epaint::PaintCallbackInfo;
use fusion::CloudPoint;
use nalgebra::Matrix4;
use thiserror::Error;

const MIN_DOT_PIXELS: f32 = 1.5;
/// x, y and z.
const POINT_BYTES: u64 = 3 * size_of::<f32>() as u64;
/// Room for the first points of a growing cloud.
const FIRST_CAPACITY: u64 = 1 << 18;

#[derive(Debug, Error)]
#[error("the scan has more points than the graphics card accepts")]
pub struct TooManyPoints;

/// Puts points in the memory of the graphics card.
pub struct Uploader {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

/// A cloud in the memory of the graphics card.
#[derive(Clone)]
pub struct Cloud {
    buffer: wgpu::Buffer,
    count: u64,
}

impl Cloud {
    pub fn len(&self) -> usize {
        self.count as usize
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}

impl Uploader {
    /// Prepares the graphics card. Call once, when the window opens.
    pub fn new(state: &RenderState, depth_format: wgpu::TextureFormat) -> Self {
        let renderer = Renderer::new(&state.device, state.target_format, depth_format);
        state.renderer.write().callback_resources.insert(renderer);
        Self {
            device: state.device.clone(),
            queue: state.queue.clone(),
        }
    }

    pub fn upload(&self, points: &[CloudPoint]) -> Result<Cloud, TooManyPoints> {
        let mut cloud = Cloud {
            buffer: self.room_for(points.len() as u64)?,
            count: 0,
        };
        self.append(&mut cloud, points)?;
        Ok(cloud)
    }

    /// Only the new points are sent. When the room is full, the graphics card
    /// copies the old ones by itself.
    pub fn append(&self, cloud: &mut Cloud, points: &[CloudPoint]) -> Result<(), TooManyPoints> {
        let count = cloud.count + points.len() as u64;
        if count * POINT_BYTES > cloud.buffer.size() {
            // Doubling keeps the number of copies small.
            let doubled = self.room_for(count * 2);
            let larger = doubled.or_else(|_| self.room_for(count))?;
            let mut commands = self.device.create_command_encoder(&Default::default());
            let used = cloud.count * POINT_BYTES;
            commands.copy_buffer_to_buffer(&cloud.buffer, 0, &larger, 0, used);
            self.queue.submit([commands.finish()]);
            cloud.buffer = larger;
        }
        let positions: Vec<[f32; 3]> = points.iter().map(|p| p.position.into()).collect();
        let bytes = bytemuck::cast_slice(&positions);
        let end = cloud.count * POINT_BYTES;
        self.queue.write_buffer(&cloud.buffer, end, bytes);
        cloud.count = count;
        Ok(())
    }

    fn room_for(&self, points: u64) -> Result<wgpu::Buffer, TooManyPoints> {
        let size = points.max(FIRST_CAPACITY) * POINT_BYTES;
        if size > self.device.limits().max_buffer_size {
            return Err(TooManyPoints);
        }
        Ok(self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("points"),
            size,
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        }))
    }
}

/// What the shader needs to know. The layout matches `View` in points.wgsl.
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct View {
    matrix: [[f32; 4]; 4],
    size: [f32; 2],
    heights: [f32; 2],
    dot_size: f32,
    min_dot_size: f32,
    padding: [f32; 2],
}

// The graphics card refuses other sizes when the window opens.
const _: () = assert!(size_of::<View>().is_multiple_of(16));

/// Everything that stays on the graphics card between pictures.
struct Renderer {
    pipeline: wgpu::RenderPipeline,
    view: wgpu::Buffer,
    view_group: wgpu::BindGroup,
}

impl Renderer {
    fn new(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("points.wgsl"));
        let view = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view"),
            size: size_of::<View>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("points"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("place_dot"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: POINT_BYTES,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth_format,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("paint_dot"),
                targets: &[Some(color_format.into())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let view_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("view"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: view.as_entire_binding(),
            }],
        });
        Self {
            pipeline,
            view,
            view_group,
        }
    }
}

/// One picture of a cloud.
pub struct Picture {
    pub cloud: Cloud,
    pub matrix: Matrix4<f32>,
    /// Width and height in pixels.
    pub size: [f32; 2],
    /// Heights with the first and last colour, in millimetres.
    pub heights: [f32; 2],
    /// Pixels covered by a dot at a distance of 1 mm.
    pub dot_size: f32,
}

impl CallbackTrait for Picture {
    fn prepare(
        &self,
        _: &wgpu::Device,
        queue: &wgpu::Queue,
        _: &ScreenDescriptor,
        _: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(renderer) = resources.get::<Renderer>() else {
            return Vec::new();
        };
        let view = View {
            matrix: self.matrix.into(),
            size: self.size,
            heights: self.heights,
            dot_size: self.dot_size,
            min_dot_size: MIN_DOT_PIXELS,
            padding: [0.0; 2],
        };
        queue.write_buffer(&renderer.view, 0, bytemuck::bytes_of(&view));
        Vec::new()
    }

    fn paint(
        &self,
        _: PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        let Some(renderer) = resources.get::<Renderer>() else {
            return;
        };
        pass.set_pipeline(&renderer.pipeline);
        pass.set_bind_group(0, &renderer.view_group, &[]);
        pass.set_vertex_buffer(0, self.cloud.buffer.slice(..));
        pass.draw(0..4, 0..self.cloud.count as u32);
    }
}
