//! Draws point clouds with the graphics card.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use eframe::egui_wgpu::{CallbackResources, CallbackTrait, RenderState, ScreenDescriptor, wgpu};
use eframe::epaint::PaintCallbackInfo;
use fusion::CloudPoint;
use nalgebra::{Matrix4, Vector3};
use thiserror::Error;

const MIN_DOT_PIXELS: f32 = 1.5;
const MIN_MARKER_PIXELS: f32 = 6.0;
/// Corners of a dot, and of a disc with 32 sides as in points.wgsl.
const DOT_VERTICES: u32 = 4;
const MARKER_VERTICES: u32 = 12 * 32;
const POINT_BYTES: u64 = size_of::<Dot>() as u64;
/// The parts of a [`Dot`], as `place_dot` in points.wgsl reads them.
const DOT_LAYOUT: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4, 2 => Snorm8x4];
/// Position and colour.
const MARKER_BYTES: u64 = size_of::<MarkerDot>() as u64;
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

/// A point as the graphics card needs it.
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct Dot {
    pub position: [f32; 3],
    /// Red, green, blue, and one unused.
    color: [u8; 4],
    /// Which way the surface faces, times 127. Zero is drawn without shade.
    normal: [i8; 4],
}

impl Dot {
    pub fn new(position: [f32; 3], [red, green, blue]: [u8; 3], normal: Vector3<f32>) -> Self {
        let [x, y, z] = normal.map(|v| (v * 127.0).round() as i8).into();
        Self {
            position,
            color: [red, green, blue, 255],
            normal: [x, y, z, 0],
        }
    }
}

impl From<&CloudPoint> for Dot {
    fn from(point: &CloudPoint) -> Self {
        Self::new(point.position.into(), [255; 3], Vector3::zeros())
    }
}

/// Where the colour of a cloud's points comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Paint {
    Height,
    /// The colours of the points themselves.
    Own,
    /// One colour for all: red, green and blue from 0 to 1.
    Same([f32; 3]),
}

impl Paint {
    /// As `paint` in points.wgsl.
    fn code(self) -> [f32; 4] {
        match self {
            Self::Height => [0.0; 4],
            Self::Own => [0.0, 0.0, 0.0, 1.0],
            Self::Same([red, green, blue]) => [red, green, blue, 2.0],
        }
    }
}

/// A marker as the graphics card needs it.
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct MarkerDot {
    pub position: [f32; 3],
    /// Red, green and blue from 0 to 1.
    pub color: [f32; 3],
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

    pub fn upload(&self, points: &[Dot]) -> Result<Cloud, TooManyPoints> {
        let mut cloud = Cloud {
            buffer: self.room_for(points.len() as u64)?,
            count: 0,
        };
        self.append(&mut cloud, points)?;
        Ok(cloud)
    }

    /// Only the new points are sent. When the room is full, the graphics card
    /// copies the old ones by itself.
    pub fn append(&self, cloud: &mut Cloud, points: &[Dot]) -> Result<(), TooManyPoints> {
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
        let end = cloud.count * POINT_BYTES;
        self.queue
            .write_buffer(&cloud.buffer, end, bytemuck::cast_slice(points));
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
    marker_size: f32,
    marker_growth: f32,
    paint: [f32; 4],
    light: [f32; 4],
}

// The graphics card refuses other sizes when the window opens.
const _: () = assert!(size_of::<View>().is_multiple_of(16));

/// Everything that stays on the graphics card between pictures.
struct Renderer {
    points: Layer,
    markers: Layer,
    /// What to draw in each part of the window.
    ready: HashMap<Place, Ready>,
}

/// Everything for one picture.
struct Ready {
    clouds: Vec<(Cloud, wgpu::BindGroup)>,
    markers: Option<(wgpu::Buffer, wgpu::BindGroup, u32)>,
}

/// Draws many copies of one shape.
struct Layer {
    /// Corners of the shape.
    vertices: u32,
    pipeline: wgpu::RenderPipeline,
}

impl Layer {
    /// Sends a view to the graphics card.
    fn bind(&self, device: &wgpu::Device, queue: &wgpu::Queue, view: &View) -> wgpu::BindGroup {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view"),
            size: size_of::<View>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&buffer, 0, bytemuck::bytes_of(view));
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("view"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        })
    }

    fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'static>,
        view: &wgpu::BindGroup,
        dots: &wgpu::Buffer,
        count: u32,
    ) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, view, &[]);
        pass.set_vertex_buffer(0, dots.slice(..));
        pass.draw(0..self.vertices, 0..count);
    }
}

impl Renderer {
    fn new(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("points.wgsl"));
        let layer = |name, dot, topology, vertices| {
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(name),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(name),
                    buffers: &[Some(dot)],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                primitive: wgpu::PrimitiveState {
                    topology,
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
            Layer { vertices, pipeline }
        };
        let points = layer(
            "place_dot",
            wgpu::VertexBufferLayout {
                array_stride: POINT_BYTES,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &DOT_LAYOUT,
            },
            wgpu::PrimitiveTopology::TriangleStrip,
            DOT_VERTICES,
        );
        let markers = layer(
            "place_marker",
            wgpu::VertexBufferLayout {
                array_stride: MARKER_BYTES,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
            },
            wgpu::PrimitiveTopology::TriangleList,
            MARKER_VERTICES,
        );
        Self {
            points,
            markers,
            ready: HashMap::new(),
        }
    }
}

/// The part of the window that shows a picture. Two at the same time must be in
/// different places.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    Main,
    Beside,
}

/// One picture of clouds and markers.
pub struct Picture {
    pub place: Place,
    pub clouds: Vec<(Cloud, Paint)>,
    /// Few enough to send again for every picture.
    pub markers: Vec<MarkerDot>,
    pub matrix: Matrix4<f32>,
    /// Direction to the viewer, where the light comes from.
    pub light: Vector3<f32>,
    /// Width and height in pixels.
    pub size: [f32; 2],
    /// Heights with the first and last colour, in millimetres.
    pub heights: [f32; 2],
    /// Diameters in millimetres.
    pub dot_size: f32,
    pub marker_size: f32,
    /// Pixels covered by 1 mm at a distance of 1 mm.
    pub magnification: f32,
}

impl CallbackTrait for Picture {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _: &ScreenDescriptor,
        _: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(renderer) = resources.get_mut::<Renderer>() else {
            return Vec::new();
        };
        let view = |paint: Paint| View {
            matrix: self.matrix.into(),
            size: self.size,
            heights: self.heights,
            dot_size: self.dot_size * self.magnification,
            min_dot_size: MIN_DOT_PIXELS,
            marker_size: self.marker_size,
            marker_growth: MIN_MARKER_PIXELS / (self.marker_size * self.magnification),
            paint: paint.code(),
            light: self.light.push(0.0).into(),
        };
        let clouds = self.clouds.iter().map(|(cloud, paint)| {
            let group = renderer.points.bind(device, queue, &view(*paint));
            (cloud.clone(), group)
        });
        let clouds = clouds.collect();
        let markers = (!self.markers.is_empty()).then(|| {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("markers"),
                size: self.markers.len() as u64 * MARKER_BYTES,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buffer, 0, bytemuck::cast_slice(&self.markers));
            let group = renderer.markers.bind(device, queue, &view(Paint::Own));
            (buffer, group, self.markers.len() as u32)
        });
        let ready = Ready { clouds, markers };
        renderer.ready.insert(self.place, ready);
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
        let Some(ready) = renderer.ready.get(&self.place) else {
            return;
        };
        for (cloud, view) in &ready.clouds {
            let count = cloud.count as u32;
            renderer.points.draw(pass, view, &cloud.buffer, count);
        }
        if let Some((buffer, view, count)) = &ready.markers {
            renderer.markers.draw(pass, view, buffer, *count);
        }
    }
}
