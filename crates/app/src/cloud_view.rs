//! Draws a point cloud with the graphics card.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use eframe::egui_wgpu::{CallbackResources, CallbackTrait, RenderState, ScreenDescriptor, wgpu};
use eframe::epaint::PaintCallbackInfo;
use fusion::CloudPoint;
use nalgebra::{Matrix4, Point3};
use wgpu::util::DeviceExt;

const MIN_DOT_PIXELS: f32 = 1.5;
/// Stray points beyond these shares of all heights don't affect the colours.
const COLOR_RANGE: [f64; 2] = [0.01, 0.99];
/// From low to high: blue, green, yellow, orange.
const COLORS: [[f32; 3]; 4] = [
    [70.0, 105.0, 200.0],
    [50.0, 175.0, 160.0],
    [225.0, 210.0, 95.0],
    [240.0, 130.0, 60.0],
];
/// The part of the points that decides where the camera looks.
const MAIN_SHARE: f64 = 0.98;

#[derive(Debug, Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Dot {
    position: [f32; 3],
    color: [u8; 4],
}

/// A cloud ready for drawing.
pub struct Cloud {
    dots: Vec<Dot>,
    pub center: Point3<f32>,
    /// Holds nearly all points, without a few far away.
    pub radius: f32,
}

impl Cloud {
    pub fn new(points: &[CloudPoint]) -> Self {
        let [mut xs, mut ys, mut zs] =
            [0, 1, 2].map(|axis| points.iter().map(|p| p.position[axis]).collect::<Vec<_>>());
        let center = Point3::new(
            at_share(&mut xs, 0.5),
            at_share(&mut ys, 0.5),
            at_share(&mut zs, 0.5),
        );
        let distance = |p: &CloudPoint| (p.position - center).norm();
        let radius = at_share(
            &mut points.iter().map(distance).collect::<Vec<_>>(),
            MAIN_SHARE,
        );
        let [low, high] = COLOR_RANGE.map(|share| at_share(&mut zs, share));
        let dots = points.iter().map(|p| Dot {
            position: p.position.into(),
            color: height_color((p.position.z - low) / (high - low).max(f32::EPSILON)),
        });
        Self {
            dots: dots.collect(),
            center,
            radius,
        }
    }

    pub fn len(&self) -> usize {
        self.dots.len()
    }
}

/// The value that is larger than the given share of all values.
fn at_share(values: &mut [f32], share: f64) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let index = ((values.len() - 1) as f64 * share).round() as usize;
    *values.select_nth_unstable_by(index, f32::total_cmp).1
}

/// Colour for a height from 0 to 1.
fn height_color(height: f32) -> [u8; 4] {
    let place = height.clamp(0.0, 1.0) * (COLORS.len() - 1) as f32;
    let index = (place as usize).min(COLORS.len() - 2);
    let share = place - index as f32;
    let mix = |i: usize| (COLORS[index][i] * (1.0 - share) + COLORS[index + 1][i] * share) as u8;
    [mix(0), mix(1), mix(2), 255]
}

/// What the shader needs to know. The layout matches `View` in points.wgsl.
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct View {
    matrix: [[f32; 4]; 4],
    size: [f32; 2],
    dot_size: f32,
    min_dot_size: f32,
}

/// Everything that stays on the graphics card between pictures.
struct Renderer {
    pipeline: wgpu::RenderPipeline,
    view: wgpu::Buffer,
    view_group: wgpu::BindGroup,
    loaded: Option<Loaded>,
}

struct Loaded {
    cloud: Arc<Cloud>,
    dots: wgpu::Buffer,
}

/// Prepares the graphics card. Call once, when the window opens.
pub fn install(state: &RenderState, depth_format: wgpu::TextureFormat) {
    let renderer = Renderer::new(&state.device, state.target_format, depth_format);
    state.renderer.write().callback_resources.insert(renderer);
}

/// The most points the graphics card accepts in one cloud.
pub fn max_points(state: &RenderState) -> usize {
    (state.device.limits().max_buffer_size / size_of::<Dot>() as u64) as usize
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
                    array_stride: size_of::<Dot>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4],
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
            loaded: None,
        }
    }
}

/// One picture of a cloud.
pub struct Picture {
    pub cloud: Arc<Cloud>,
    pub matrix: Matrix4<f32>,
    /// Width and height in pixels.
    pub size: [f32; 2],
    /// Pixels covered by a dot at a distance of 1 mm.
    pub dot_size: f32,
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
        let view = View {
            matrix: self.matrix.into(),
            size: self.size,
            dot_size: self.dot_size,
            min_dot_size: MIN_DOT_PIXELS,
        };
        queue.write_buffer(&renderer.view, 0, bytemuck::bytes_of(&view));
        let is_loaded = |l: &Loaded| Arc::ptr_eq(&l.cloud, &self.cloud);
        if !renderer.loaded.as_ref().is_some_and(is_loaded) {
            let dots = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("points"),
                contents: bytemuck::cast_slice(&self.cloud.dots),
                usage: wgpu::BufferUsages::VERTEX,
            });
            renderer.loaded = Some(Loaded {
                cloud: self.cloud.clone(),
                dots,
            });
        }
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
        let Some(loaded) = &renderer.loaded else {
            return;
        };
        pass.set_pipeline(&renderer.pipeline);
        pass.set_bind_group(0, &renderer.view_group, &[]);
        pass.set_vertex_buffer(0, loaded.dots.slice(..));
        pass.draw(0..4, 0..loaded.cloud.len() as u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_stray_points_do_not_change_the_view() {
        let point = |x: f32, y: f32, z: f32| CloudPoint {
            position: Point3::new(x, y, z),
            frame: 0,
        };
        let mut points: Vec<_> = (0..1000)
            .map(|i| point((i % 10) as f32, (i / 10 % 10) as f32, (i / 100) as f32))
            .collect();
        points.extend([point(5000.0, 0.0, 0.0), point(0.0, 0.0, -9000.0)]);
        let cloud = Cloud::new(&points);
        assert_eq!(cloud.len(), 1002);
        assert!((cloud.center - Point3::new(4.5, 4.5, 4.5)).norm() < 1.0);
        assert!((5.0..9.0).contains(&cloud.radius), "{}", cloud.radius);
        assert_ne!(cloud.dots[0].color, cloud.dots[999].color);
    }

    #[test]
    fn empty_and_flat_clouds_are_fine() {
        assert_eq!(Cloud::new(&[]).len(), 0);
        let point = CloudPoint {
            position: Point3::origin(),
            frame: 0,
        };
        assert_eq!(Cloud::new(&[point; 5]).len(), 5);
    }
}
