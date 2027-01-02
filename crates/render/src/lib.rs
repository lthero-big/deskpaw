//! 用 `wgpu` 画角色。窗口由调用方负责，这里只往给定的贴图上画。
//!
//! 输出是预乘透明度，目标贴图要用非 sRGB 格式（例如 `Bgra8Unorm`），颜色才与上游一致。

mod clip;
pub mod device;
mod layer;
mod offscreen;
mod sticker;
mod timer;

pub use clip::bounds;
pub use layer::{Layer, Layers};
pub use offscreen::Offscreen;

use cat_core::{
    quadruped::{Prim, RigFrame, Uniforms, MAX_PRIMS},
    Character, Drawing, Look, PictureFrame,
};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::{self, Receiver, TryRecvError};
#[cfg(target_arch = "wasm32")]
use std::sync::mpsc::{Receiver, TryRecvError};
use std::cell::{Cell, RefCell};
use wgpu::util::{DeviceExt, TextureDataOrder};

/// 画布的哪一部分画到贴图上。
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// 每个画布单位占多少像素。
    pub scale: f32,
    /// 贴图左下角对应的画布位置。
    pub origin: [f32; 2],
    /// 贴图高度，像素。
    pub height: u32,
}

/// 某个角色画之前要准备好的东西。换角色时重新 [`Renderer::load`]。
pub struct Skin(Option<wgpu::BindGroup>);

/// 从上次读取以来做了多少事。与电脑快慢无关，用来防止以后变慢。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub submits: u32,
    pub draws: u32,
    /// 为小图新建贴图的次数。
    pub textures: u32,
    /// 上传的小图像素，字节。
    pub uploaded: u64,
    /// 逐像素计算角色的面积，像素。
    pub shaded: u64,
}

enum ExtrasPipe {
    Idle,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    Building(Receiver<wgpu::RenderPipeline>),
    Ready(wgpu::RenderPipeline),
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    rig: wgpu::RenderPipeline,
    rig_layout: wgpu::PipelineLayout,
    rig_extras: RefCell<ExtrasPipe>,
    sync_extras: bool,
    force_extras: Cell<bool>,
    rig_uniforms: wgpu::Buffer,
    rig_prims: wgpu::Buffer,
    rig_group: wgpu::BindGroup,
    picture: wgpu::RenderPipeline,
    picture_uniforms: wgpu::Buffer,
    picture_group: wgpu::BindGroup,
    sampler: wgpu::Sampler,
    timer: Option<timer::Timer>,
    layer: wgpu::RenderPipeline,
    layer_behind: wgpu::RenderPipeline,
    layer_group: wgpu::BindGroupLayout,
    cull: bool,
    counts: Cell<Counts>,
}

const PICTURE_UNIFORMS: u64 = 64;

impl Renderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        Self::with_culling(device, queue, format, true)
    }

    /// `cull` 为 `false` 时每个像素都计算全部骨头，慢得多，只用来核对画面。
    pub fn with_culling(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat, cull: bool) -> Self {
        let pipeline_with = |label, source, blend, constants: &[(&str, f64)], layout: Option<&wgpu::PipelineLayout>| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(label), source });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout,
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    compilation_options: wgpu::PipelineCompilationOptions { constants, ..Default::default() },
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: Default::default() })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = |label, source, blend, constants| pipeline_with(label, source, blend, constants, None);
        let buffer = |label, size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let group = |pipeline: &wgpu::RenderPipeline, buffers: &[&wgpu::Buffer]| {
            let entries: Vec<_> = (0..)
                .zip(buffers)
                .map(|(binding, b)| wgpu::BindGroupEntry { binding, resource: b.as_entire_binding() })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            })
        };
        let wgsl = |text: &'static str| wgpu::ShaderSource::Wgsl(text.into());
        let rig_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cat layout"),
            entries: &[0u32, 1].map(|binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }),
        });
        let rig_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cat pipeline layout"),
            bind_group_layouts: &[Some(&rig_bgl)],
            immediate_size: 0,
        });
        let base_c = [("CULL", f64::from(u8::from(cull)))];
        let rig = pipeline_with("cat", wgsl(include_str!("cat.wgsl")), None, &base_c, Some(&rig_layout));
        let picture = pipeline("picture", wgsl(include_str!("picture.wgsl")), None, &[]);
        let over = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        // 垫在已经画好的角色下面，与先画小图再画角色的效果相同。
        let under = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::OneMinusDstAlpha,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let under = Some(wgpu::BlendState { color: under, alpha: under });
        // 上下两种小图共用贴图，所以要共用同一个布局。
        let layer_group = layer::group_layout(device);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("layer"),
            bind_group_layouts: &[Some(&layer_group)],
            immediate_size: 0,
        });
        let layer = pipeline_with("layer", wgsl(include_str!("layer.wgsl")), over, &[], Some(&layout));
        let layer_behind = pipeline_with("layer behind", wgsl(include_str!("layer.wgsl")), under, &[], Some(&layout));
        let rig_uniforms = buffer("cat uniforms", size_of::<Uniforms>() as u64);
        let rig_prims = buffer("cat bones", (size_of::<Prim>() * MAX_PRIMS) as u64);
        let picture_uniforms = buffer("picture uniforms", PICTURE_UNIFORMS);
        Renderer {
            rig_group: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &rig_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: rig_uniforms.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: rig_prims.as_entire_binding() },
                ],
            }),
            picture_group: group(&picture, &[&picture_uniforms]),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            }),
            device: device.clone(),
            queue: queue.clone(),
            format,
            rig,
            rig_layout,
            rig_extras: RefCell::new(ExtrasPipe::Idle),
            sync_extras: false,
            force_extras: Cell::new(false),
            rig_uniforms,
            rig_prims,
            picture,
            picture_uniforms,
            timer: None,
            layer,
            layer_behind,
            layer_group,
            cull,
            counts: Cell::default(),
        }
    }

    /// 开始测量显卡耗时。设备要启用 `TIMESTAMP_QUERY`，否则什么也不做。
    pub fn measure(&mut self) {
        self.timer = timer::Timer::new(&self.device, &self.queue);
    }

    /// 取走新得到的显卡耗时，毫秒。结果会晚几帧。
    pub fn timings(&self) -> Vec<f32> {
        self.timer.as_ref().map_or(Vec::new(), |t| t.take(&self.device))
    }

    /// 准备一个角色。图片角色的图片打不开时返回原因。
    pub fn load(&self, c: &Character) -> Result<Skin, String> {
        let Look::Picture(spec) = &c.look else { return Ok(Skin(None)) };
        let mut level = sticker::make(spec)?;
        // 角色常画得比原图小，逐级缩小后再取样才不会有锯齿
        let (mut data, mut levels) = (level.as_raw().clone(), 1);
        while level.width() > 16 {
            level = halve(&level);
            data.extend_from_slice(level.as_raw());
            levels += 1;
        }
        let texture = self.device.create_texture_with_data(
            &self.queue,
            &wgpu::TextureDescriptor {
                label: Some("sticker"),
                size: wgpu::Extent3d { width: sticker::SIZE, height: sticker::SIZE, depth_or_array_layers: 1 },
                mip_level_count: levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            },
            TextureDataOrder::LayerMajor,
            &data,
        );
        let view = texture.create_view(&Default::default());
        Ok(Skin(Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sticker"),
            layout: &self.picture.get_bind_group_layout(1),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        }))))
    }

    /// 取走从上次以来的计数。
    pub fn counts(&self) -> Counts {
        self.counts.take()
    }

    fn count(&self, add: impl FnOnce(&mut Counts)) {
        let mut counts = self.counts.get();
        add(&mut counts);
        self.counts.set(counts);
    }

    /// 清空 `target` 并画上一帧。`skin` 要来自同一个角色。
    pub fn draw(&self, drawing: &Drawing, skin: &Skin, target: &wgpu::TextureView, view: View) {
        self.draw_with(drawing, skin, target, view, &Layers::default());
    }

    /// 是否已创建（或正在后台创建）扩展管线。未穿新形状服装时应始终为 `false`。
    pub fn extras_pipeline_created(&self) -> bool {
        !matches!(*self.rig_extras.borrow(), ExtrasPipe::Idle)
    }

    /// 离线渲染与启动预热设为 `true`（首次需要时同步就绪）；实时桌面窗口默认 `false`（后台编译、不卡猫）。
    pub fn set_sync_extras(&mut self, sync: bool) {
        self.sync_extras = sync;
    }

    /// 当前是否以同步方式创建扩展管线。
    pub fn sync_extras(&self) -> bool {
        self.sync_extras
    }

    /// 强制走扩展管线（仅供测试核对基础管线与扩展管线逐像素一致）。
    pub fn set_force_extras(&self, force: bool) {
        self.force_extras.set(force);
    }

    /// 在后台预热扩展管线（幂等）；不阻塞调用线程。
    pub fn warm_extras(&self) {
        let mut slot = self.rig_extras.borrow_mut();
        if !matches!(*slot, ExtrasPipe::Idle) {
            return;
        }
        *slot = self.start_extras_async();
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn start_extras_async(&self) -> ExtrasPipe {
        let (tx, rx) = mpsc::channel();
        let device = self.device.clone();
        let layout = self.rig_layout.clone();
        let format = self.format;
        let cull = self.cull;
        let spawned = std::thread::Builder::new().name("cat-extras-pipe".into()).spawn(move || {
            let pipe = Self::build_extras_pipeline(&device, &layout, format, cull);
            let _ = tx.send(pipe);
        });
        if spawned.is_ok() {
            ExtrasPipe::Building(rx)
        } else {
            ExtrasPipe::Ready(Self::build_extras_pipeline(&self.device, &self.rig_layout, self.format, self.cull))
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn start_extras_async(&self) -> ExtrasPipe {
        ExtrasPipe::Ready(Self::build_extras_pipeline(&self.device, &self.rig_layout, self.format, self.cull))
    }

    /// 非阻塞检查后台编译是否刚完成；完成瞬间返回 `true`（便于界面触发一次重绘）。
    pub fn poll_extras_ready(&self) -> bool {
        let mut slot = self.rig_extras.borrow_mut();
        if let ExtrasPipe::Building(rx) = &*slot {
            match rx.try_recv() {
                Ok(pipe) => {
                    *slot = ExtrasPipe::Ready(pipe);
                    return true;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => *slot = ExtrasPipe::Idle,
            }
        }
        false
    }

    /// 扩展管线是否已经就绪（非阻塞）。
    pub fn extras_ready(&self) -> bool {
        let _ = self.poll_extras_ready();
        matches!(*self.rig_extras.borrow(), ExtrasPipe::Ready(_))
    }

    fn build_extras_pipeline(
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        format: wgpu::TextureFormat,
        cull: bool,
    ) -> wgpu::RenderPipeline {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cat extras"),
            source: wgpu::ShaderSource::Wgsl(include_str!("cat_extras.wgsl").into()),
        });
        let constants = [("CULL", f64::from(u8::from(cull)))];
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cat extras"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: wgpu::PipelineCompilationOptions { constants: &constants, ..Default::default() },
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: Default::default() })],
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    /// 在需要扩展管线时按需触发创建；实时窗口模式下后台编译并在编译期间用基础管线继续绘制，避免卡顿或消失。
    fn ensure_extras(&self) {
        let mut slot = self.rig_extras.borrow_mut();
        match &*slot {
            ExtrasPipe::Ready(_) => return,
            ExtrasPipe::Building(rx) => {
                if self.sync_extras {
                    if let Ok(pipe) = rx.recv() {
                        *slot = ExtrasPipe::Ready(pipe);
                    }
                } else {
                    match rx.try_recv() {
                        Ok(pipe) => *slot = ExtrasPipe::Ready(pipe),
                        Err(TryRecvError::Empty) => {}
                        Err(TryRecvError::Disconnected) => *slot = ExtrasPipe::Idle,
                    }
                }
                return;
            }
            ExtrasPipe::Idle => {}
        }
        if self.sync_extras {
            let pipe = Self::build_extras_pipeline(&self.device, &self.rig_layout, self.format, self.cull);
            *slot = ExtrasPipe::Ready(pipe);
        } else {
            *slot = self.start_extras_async();
        }
    }

    /// 与 [`Renderer::draw`] 相同，并在同一次提交里画上 `layers`。
    pub fn draw_with(&self, drawing: &Drawing, skin: &Skin, target: &wgpu::TextureView, view: View, layers: &Layers) {
        let size = target.texture().size();
        match drawing {
            Drawing::Rig(f) => {
                self.write_rig(f, view);
                let area = if self.cull { clip::bounds(f, view, size) } else { [0, 0, size.width, size.height] };
                let u = &f.uniforms;
                let has_special_prim = f.prims.iter().any(|p| p.info[0] == 10.0 && p.info[3] > 2.5);
                let needs_extras = self.force_extras.get()
                    || u.p1[0] >= 9.5
                    || has_special_prim
                    || u.hood.color[3] > 0.0
                    || u.coat[0].color[3] > 0.0
                    || u.coat[1].color[3] > 0.0
                    || u.drapes[0].top[3] > 0.0
                    || u.drapes[1].top[3] > 0.0;
                if needs_extras {
                    self.ensure_extras();
                    let slot = self.rig_extras.borrow();
                    if let ExtrasPipe::Ready(pipe) = &*slot {
                        self.pass(target, pipe, &[&self.rig_group], area, layers);
                        return;
                    }
                }
                self.pass(target, &self.rig, &[&self.rig_group], area, layers);
            }
            Drawing::Picture(f) => {
                self.write_picture(f, view);
                let art = skin.0.as_ref().expect("图片角色要用自己的 Skin");
                let area =
                    if self.cull { clip::picture_bounds(f, view, size) } else { [0, 0, size.width, size.height] };
                self.pass(target, &self.picture, &[&self.picture_group, art], area, layers);
            }
        }
    }

    /// `area` 是角色所在的范围：左、上、宽、高。范围外保持透明。
    fn pass(
        &self,
        target: &wgpu::TextureView,
        pipeline: &wgpu::RenderPipeline,
        groups: &[&wgpu::BindGroup],
        area: [u32; 4],
        layers: &Layers,
    ) {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                timestamp_writes: self.timer.as_ref().and_then(timer::Timer::writes),
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            for (i, g) in (0..).zip(groups) {
                pass.set_bind_group(i, *g, &[]);
            }
            let [x, y, w, h] = area;
            if w > 0 && h > 0 {
                pass.set_scissor_rect(x, y, w, h);
                pass.draw(0..3, 0..1);
            }
            layers.draw(self, &mut pass, target.texture().size());
        }
        self.count(|c| {
            c.submits += 1;
            c.draws += 1;
            c.shaded += u64::from(area[2]) * u64::from(area[3]);
        });
        match &self.timer {
            Some(timer) => timer.submit(&self.queue, encoder),
            None => drop(self.queue.submit([encoder.finish()])),
        }
    }

    fn write_rig(&self, f: &RigFrame, v: View) {
        let [ox, oy] = v.origin;
        let mut u = f.uniforms;
        let prims: Vec<Prim> = f.prims[..f.prims.len().min(MAX_PRIMS)]
            .iter()
            .map(|p| {
                let mut p = *p;
                for q in [&mut p.a, &mut p.b] {
                    q[0] -= ox;
                    q[1] -= oy;
                }
                for i in 0..4 {
                    p.sh[i] -= v.origin[i % 2];
                }
                p.color[3] = clip::reach(&p);
                p
            })
            .collect();
        u.view = [v.scale, v.height as f32, prims.len() as f32, u.view[3]];
        u.head_c[0] -= ox;
        u.head_c[1] -= oy;
        let mut active_drapes = 0usize;
        let mut compacted = [cat_core::quadruped::Drape::default(); 2];
        for d in &u.drapes {
            if d.top[3] > 0.0 && active_drapes < 2 {
                let mut d = *d;
                d.top[0] -= ox;
                d.top[1] -= oy;
                d.bot[0] -= ox;
                d.bot[1] -= oy;
                for i in 0..4 {
                    d.sh[i] -= v.origin[i % 2];
                }
                compacted[active_drapes] = d;
                active_drapes += 1;
            }
        }
        let has_leaf = prims.iter().any(|p| p.info[0] == 10.0 && p.info[3] > 2.5 && p.info[3] < 4.5);
        u.drapes = compacted;
        u.hood.extra[1] = active_drapes as f32;
        u.hood.extra[2] = 4.0;
        u.hood.extra[3] = if has_leaf { 1.0 } else { 0.0 };
        self.queue.write_buffer(&self.rig_uniforms, 0, bytemuck::bytes_of(&u));
        self.queue.write_buffer(&self.rig_prims, 0, bytemuck::cast_slice(&prims));
    }

    fn write_picture(&self, f: &PictureFrame, v: View) {
        let [ox, oy] = v.origin;
        let (sin, cos) = f.rotation.sin_cos();
        let level = (sticker::SIZE as f32 / (f.side * v.scale)).log2().max(0.0);
        let u: [[f32; 4]; 4] = [
            [v.scale, v.height as f32, level, 0.0],
            [f.at[0] - ox, f.at[1] - oy, cos, sin],
            [f.side * f.scale[0], f.side * f.scale[1], f.foot, f.shadow_alpha],
            [f.shadow[0] - ox, f.shadow[1] - oy, f.shadow[2], f.shadow[3]],
        ];
        self.queue.write_buffer(&self.picture_uniforms, 0, bytemuck::bytes_of(&u));
    }
}

/// 缩小一半，每四个像素取平均。
fn halve(i: &image::RgbaImage) -> image::RgbaImage {
    image::RgbaImage::from_fn(i.width() / 2, i.height() / 2, |x, y| {
        let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(a, b)| i.get_pixel(x * 2 + a, y * 2 + b).0);
        image::Rgba(std::array::from_fn(|c| (four.iter().map(|p| p[c] as u32).sum::<u32>() / 4) as u8))
    })
}

/// 网页端精简渲染器：采用 `Rgba32Float` 贴图 `textureLoad` 规避 Windows ANGLE/D3D11 (FXC)
/// 动态 uniform 结构体数组编译瓶颈，仅按需编译基础管线（`cat.wgsl`）或扩展管线（`cat_extras.wgsl`），
/// 桌面端 `cat.wgsl` 与 `Renderer` 保持原样零改动。
#[cfg(target_arch = "wasm32")]
fn create_web_rig_bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("web cat layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
        ],
    })
}

#[cfg(target_arch = "wasm32")]
fn web_rig_wgsl(extras: bool) -> String {
    let raw = if extras { include_str!("cat_extras.wgsl") } else { include_str!("cat.wgsl") };
    // 网页端消除全部动态 uniform 结构体数组索引（pr[i]、pr[win]、pr[belly_limb_i]、u.paint[part]、u.drapes[di]）
    // 以及 4x fwidth 超采样双倍内联：改由 6x142 Rgba32Float 贴图 textureLoad 读取，
    // 彻底避免 Windows ANGLE/D3D11 (FXC) 编译单份着色器耗时 38–78 秒。
    let helper = r#"@group(0) @binding(1) var pr_tex: texture_2d<f32>;
fn load_prim(i: i32) -> Prim {
    return Prim(
        textureLoad(pr_tex, vec2i(0, i), 0),
        textureLoad(pr_tex, vec2i(1, i), 0),
        textureLoad(pr_tex, vec2i(2, i), 0),
        textureLoad(pr_tex, vec2i(3, i), 0),
        textureLoad(pr_tex, vec2i(4, i), 0),
        textureLoad(pr_tex, vec2i(5, i), 0),
    );
}
fn load_paint(i: i32) -> Paint {
    let row = 128 + i;
    return Paint(
        textureLoad(pr_tex, vec2i(0, row), 0),
        textureLoad(pr_tex, vec2i(1, row), 0),
        textureLoad(pr_tex, vec2i(2, row), 0),
    );
}"#;
    let mut s = raw
        .replace("@group(0) @binding(1) var<uniform> pr: array<Prim, 128>;", helper)
        .replace("pr[i]", "load_prim(i)")
        .replace("pr[win]", "load_prim(win)")
        .replace("pr[belly_limb_i]", "load_prim(belly_limb_i)")
        .replace("pr[0]", "load_prim(0)")
        .replace("u.paint[part + 7]", "load_paint(part + 7)")
        .replace("u.paint[part]", "load_paint(part)")
        .replace("u.paint[0]", "load_paint(0)");
    if extras {
        s = s.replace(
            "let hit = eval_drape(u.drapes[di], p, aa);",
            "var dr = u.drapes[0]; if di > 0 { dr = u.drapes[1]; } let hit = eval_drape(dr, p, aa);",
        );
    }
    let marker = "@fragment fn fs(";
    if let Some(pos) = s.rfind(marker) {
        s.truncate(pos);
        if extras {
            s.push_str("@fragment fn fs(@builtin(position) pos: vec4f) -> @location(0) vec4f {\n    return shade(pos.xy, eval_drapes(pos.xy));\n}\n");
        } else {
            s.push_str("@fragment fn fs(@builtin(position) pos: vec4f) -> @location(0) vec4f {\n    return shade(pos.xy);\n}\n");
        }
    }
    s
}

#[cfg(target_arch = "wasm32")]
fn create_web_rig_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    extras: bool,
) -> wgpu::RenderPipeline {
    let label = if extras { "cat extras" } else { "cat" };
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(web_rig_wgsl(extras).into()),
    });
    let constants = [("CULL", 1.0)];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: wgpu::PipelineCompilationOptions { constants: &constants, ..Default::default() },
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: Default::default(),
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(target_arch = "wasm32")]
fn web_rig_needs_extras(f: &RigFrame) -> bool {
    let u = &f.uniforms;
    let has_special_prim = f.prims.iter().any(|p| p.info[0] == 10.0 && p.info[3] > 2.5);
    u.p1[0] >= 9.5
        || has_special_prim
        || u.hood.color[3] > 0.0
        || u.coat[0].color[3] > 0.0
        || u.coat[1].color[3] > 0.0
        || u.drapes[0].top[3] > 0.0
        || u.drapes[1].top[3] > 0.0
}

#[cfg(target_arch = "wasm32")]
pub struct WebRigRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    rig: wgpu::RenderPipeline,
    rig_layout: wgpu::PipelineLayout,
    rig_extras: RefCell<Option<wgpu::RenderPipeline>>,
    rig_uniforms: wgpu::Buffer,
    rig_data_tex: wgpu::Texture,
    rig_group: wgpu::BindGroup,
    counts: Cell<Counts>,
}

#[cfg(target_arch = "wasm32")]
impl WebRigRenderer {
    const DATA_TEX_W: u32 = 6;
    const DATA_TEX_H: u32 = (MAX_PRIMS as u32) + 14;

    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let rig_bgl = create_web_rig_bind_group_layout(device);
        let rig_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("web cat layout"),
            bind_group_layouts: &[Some(&rig_bgl)],
            immediate_size: 0,
        });
        let rig = create_web_rig_pipeline(device, &rig_layout, format, false);
        let rig_uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cat uniforms"),
            size: size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let rig_data_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cat bones tex"),
            size: wgpu::Extent3d { width: Self::DATA_TEX_W, height: Self::DATA_TEX_H, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let rig_data_view = rig_data_tex.create_view(&Default::default());
        let rig_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &rig_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: rig_uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&rig_data_view) },
            ],
        });
        Self {
            device: device.clone(),
            queue: queue.clone(),
            format,
            rig,
            rig_layout,
            rig_extras: RefCell::new(None),
            rig_uniforms,
            rig_data_tex,
            rig_group,
            counts: Cell::default(),
        }
    }

    pub fn extras_pipeline_created(&self) -> bool {
        self.rig_extras.borrow().is_some()
    }

    pub fn compile_extras(&self) -> bool {
        self.ensure_extras_ready()
    }

    pub fn ensure_extras_ready(&self) -> bool {
        let mut slot = self.rig_extras.borrow_mut();
        if slot.is_some() {
            return false;
        }
        *slot = Some(create_web_rig_pipeline(&self.device, &self.rig_layout, self.format, true));
        true
    }

    pub fn precompile_extras_only(device: &wgpu::Device, format: wgpu::TextureFormat) {
        let rig_bgl = create_web_rig_bind_group_layout(device);
        let rig_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("web cat layout"),
            bind_group_layouts: &[Some(&rig_bgl)],
            immediate_size: 0,
        });
        let _pipeline = create_web_rig_pipeline(device, &rig_layout, format, true);
    }

    pub fn counts(&self) -> Counts {
        self.counts.take()
    }

    pub fn draw_clipped(&self, frame: &RigFrame, target: &wgpu::TextureView, view: View, clip_top: u32) {
        let size = target.texture().size();
        self.draw_clipped_rect(frame, target, view, true, [0, clip_top, size.width, size.height]);
    }

    pub fn draw_over(&self, frame: &RigFrame, target: &wgpu::TextureView, view: View) {
        let size = target.texture().size();
        self.draw_clipped_rect(frame, target, view, false, [0, 0, size.width, size.height]);
    }

    pub fn draw_clipped_rect(
        &self,
        frame: &RigFrame,
        target: &wgpu::TextureView,
        view: View,
        clear: bool,
        clip_rect: [u32; 4],
    ) {
        self.draw_inner(frame, target, view, clear, clip_rect);
    }

    pub fn clear(&self, target: &wgpu::TextureView) {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
        }
        self.queue.submit([encoder.finish()]);
    }

    fn draw_inner(&self, f: &RigFrame, target: &wgpu::TextureView, v: View, clear: bool, clip_rect: [u32; 4]) {
        let [ox, oy] = v.origin;
        let mut u = f.uniforms;
        let prims: Vec<Prim> = f.prims[..f.prims.len().min(MAX_PRIMS)]
            .iter()
            .map(|p| {
                let mut p = *p;
                for q in [&mut p.a, &mut p.b] {
                    q[0] -= ox;
                    q[1] -= oy;
                }
                for i in 0..4 {
                    p.sh[i] -= v.origin[i % 2];
                }
                p.color[3] = clip::reach(&p);
                p
            })
            .collect();
        u.view = [v.scale, v.height as f32, prims.len() as f32, u.view[3]];
        u.head_c[0] -= ox;
        u.head_c[1] -= oy;
        let mut active_drapes = 0usize;
        let mut compacted = [cat_core::quadruped::Drape::default(); 2];
        for d in &u.drapes {
            if d.top[3] > 0.0 && active_drapes < 2 {
                let mut d = *d;
                d.top[0] -= ox;
                d.top[1] -= oy;
                d.bot[0] -= ox;
                d.bot[1] -= oy;
                for i in 0..4 {
                    d.sh[i] -= v.origin[i % 2];
                }
                compacted[active_drapes] = d;
                active_drapes += 1;
            }
        }
        let has_leaf = prims.iter().any(|p| p.info[0] == 10.0 && p.info[3] > 2.5 && p.info[3] < 4.5);
        u.drapes = compacted;
        u.hood.extra[1] = active_drapes as f32;
        u.hood.extra[2] = 4.0;
        u.hood.extra[3] = if has_leaf { 1.0 } else { 0.0 };
        self.queue.write_buffer(&self.rig_uniforms, 0, bytemuck::bytes_of(&u));

        if !prims.is_empty() {
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.rig_data_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                bytemuck::cast_slice(&prims),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(Self::DATA_TEX_W * 16),
                    rows_per_image: None,
                },
                wgpu::Extent3d { width: Self::DATA_TEX_W, height: prims.len() as u32, depth_or_array_layers: 1 },
            );
        }
        let mut paint_rows = [[0.0f32; 24]; 14];
        for (dst, p) in paint_rows.iter_mut().zip(u.paint.iter()) {
            dst[0..4].copy_from_slice(&p.color);
            dst[4..8].copy_from_slice(&p.stripe);
            dst[8..12].copy_from_slice(&p.range);
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.rig_data_tex,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 128, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&paint_rows),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(Self::DATA_TEX_W * 16),
                rows_per_image: None,
            },
            wgpu::Extent3d { width: Self::DATA_TEX_W, height: 14, depth_or_array_layers: 1 },
        );

        let needs_extras = web_rig_needs_extras(f);
        let size = target.texture().size();
        let raw = clip::bounds(f, v, size);
        let clip_l = clip_rect[0].min(size.width);
        let clip_t = clip_rect[1].min(size.height);
        let clip_r = clip_rect[2].min(size.width).max(clip_l);
        let clip_b = clip_rect[3].min(size.height).max(clip_t);
        let x0 = raw[0].max(clip_l);
        let y0 = raw[1].max(clip_t);
        let x1 = (raw[0].saturating_add(raw[2])).min(clip_r);
        let y1 = (raw[1].saturating_add(raw[3])).min(clip_b);
        let area = [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)];

        let extras_guard = self.rig_extras.borrow();
        let pipeline = if needs_extras { extras_guard.as_ref().unwrap_or(&self.rig) } else { &self.rig };

        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let load = if clear { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) } else { wgpu::LoadOp::Load };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &self.rig_group, &[]);
            let [x, y, w, h] = area;
            if w > 0 && h > 0 {
                pass.set_scissor_rect(x, y, w, h);
                pass.draw(0..3, 0..1);
            }
            // WebGL2 present 的 blitFramebuffer 受当前裁剪框影响，结束前还原为全画布。
            pass.set_scissor_rect(0, 0, size.width, size.height);
        }
        let mut c = self.counts.get();
        c.submits += 1;
        c.draws += 1;
        c.shaded += u64::from(area[2]) * u64::from(area[3]);
        self.counts.set(c);
        self.queue.submit([encoder.finish()]);
    }
}
