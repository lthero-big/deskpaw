//! 把画面放到透明窗口上的两种方式。
use super::window::Overlay;
use super::Result;
use crate::options::Display;
use crate::perf::{self, Phase};
use crate::render::{Frame, Gpu, Offscreen, FORMAT};
use crate::scene::Scene;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
use std::ffi::c_void;
use std::num::NonZeroIsize;
use std::sync::Arc;
use windows::Win32::Foundation::{COLORREF, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER,
    BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

/// 后台只用离屏纹理，不持有窗口或交换链。退出时可以直接放下线程句柄。
pub struct Prepared {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    gpu: Gpu,
}

pub type Preparation = std::thread::JoinHandle<std::result::Result<Prepared, String>>;

pub fn prepare(
    character: &cat_core::Character,
    catalog: Option<Arc<cat_update::content::Catalog>>,
    settings: &cat_settings::Settings,
) -> std::io::Result<Preparation> {
    // 性能开关是线程局部的，必须从窗口线程传进来。
    let measure = perf::on();
    let character = character.clone();
    let settings = settings.clone();
    std::thread::Builder::new().name("prepare-display".into()).spawn(move || {
        let start = std::time::Instant::now();
        let instance = cat_render::device::instance();
        let (mut gpu, adapter) = Gpu::new(&instance, measure).map_err(|e| e.to_string())?;
        let ready = start.elapsed();
        // 软件渲染器可能到第一次执行才编译。按当前实际穿搭读回小画面：
        // 未穿新形状服装时不创建扩展管线，穿着新服装启动时也在后台线程一次性编译完成。
        gpu.set_sync_extras(true);
        let scene = Scene::with_catalog(&character, catalog, 1, &settings);
        let off = Offscreen::new(&gpu, Frame::new(0.36));
        gpu.read(&off, &scene, 0.36, |_| {}).map_err(|e| e.to_string())?;
        gpu.set_sync_extras(false);
        let drawn = start.elapsed();
        super::log(&format!(
            "后台设备和管线 {:.1?}，首次离屏绘制含读回 {:.1?}，显卡绘制角色毫秒 {:?}",
            ready,
            drawn - ready,
            gpu.timings()
        ));
        if let Some(error) = gpu.fault() {
            return Err(error);
        }
        Ok(Prepared { instance, adapter, gpu })
    })
}

pub enum Presenter {
    /// 显卡直接显示：DirectComposition 交换链，预乘透明度。
    ///
    /// 窗口的位置和大小、交换链的大小、画面内容无法一起生效，中间会露出空白或错位的画面。
    /// 所以窗口和交换链一直是能放下最大角色的 `frame`，角色变大变小只改画面内容。
    Direct {
        surface: wgpu::Surface<'static>,
        config: wgpu::SurfaceConfiguration,
        gpu: Gpu,
        frame: Frame,
        at: Option<POINT>,
    },
    /// 上游的做法：读回像素，再用 UpdateLayeredWindow 同时更新位置、大小和画面，
    /// 不会露出中间状态。图片越大读回越慢，所以刚好放下现在的角色，大小变了就重建。
    Layered { picture: Picture, off: Offscreen, gpu: Gpu },
}

impl Presenter {
    /// `room` 能放下最大的角色。
    pub fn new(display: Display, overlay: &Overlay, room: Frame, preparation: Preparation) -> Result<Self> {
        let Prepared { instance, adapter, gpu } = preparation.join().map_err(|_| "后台准备显示失败")??;
        if display == Display::Layered {
            return Ok(Self::Layered { picture: Picture::new(room.size)?, off: Offscreen::new(&gpu, room), gpu });
        }

        let hwnd = NonZeroIsize::new(overlay.hwnd.0 as isize).ok_or("窗口无效")?;
        // 安全性：窗口由调用者持有，且在 Presenter 之后才销毁。
        let surface = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(RawDisplayHandle::Windows(WindowsDisplayHandle::new())),
                raw_window_handle: RawWindowHandle::Win32(Win32WindowHandle::new(hwnd)),
            })
        }?;
        if !adapter.is_surface_supported(&surface) {
            return Err("显卡不支持这个窗口".into());
        }
        let can = surface.get_capabilities(&adapter);
        if !can.alpha_modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) || !can.formats.contains(&FORMAT) {
            return Err("这台电脑不支持 wgpu 透明窗口，请改用 --display layered 启动".into());
        }
        let mut config = surface.get_default_config(&adapter, room.size.0, room.size.1).ok_or("显卡不支持这个窗口")?;
        config.format = FORMAT;
        config.alpha_mode = wgpu::CompositeAlphaMode::PreMultiplied;
        // 主循环已经和合成器同步，这里不再排队，以减少延迟。
        config.present_mode = wgpu::PresentMode::Mailbox;
        config.desired_maximum_frame_latency = 1;
        overlay.place(POINT::default(), room.size)?;
        surface.configure(&gpu.device, &config);
        Ok(Self::Direct { surface, config, gpu, frame: room, at: None })
    }

    pub fn gpu_name(&self) -> &str {
        match self {
            Self::Direct { gpu, .. } | Self::Layered { gpu, .. } => &gpu.name,
        }
    }

    /// 主动丢掉设备，测试恢复用。
    pub fn lose(&self) {
        let (Self::Direct { gpu, .. } | Self::Layered { gpu, .. }) = self;
        gpu.device.destroy();
    }

    pub fn timings(&self) -> Vec<f32> {
        match self {
            Self::Direct { gpu, .. } | Self::Layered { gpu, .. } => gpu.timings(),
        }
    }

    /// 显示一帧，脚底在 `feet`。`room` 只在屏幕增减或改了缩放比例时才变，这时才重建。
    /// 仅在提交新画面后返回 true。跳帧时隐藏的窗口应继续等待。
    pub fn show(&mut self, overlay: &Overlay, feet: POINT, room: Frame, scene: &Scene, scale: f64) -> Result<bool> {
        let mut presented = true;
        let corner = |f: &Frame| POINT { x: feet.x - f.feet.0 as i32, y: feet.y - f.feet.1 as i32 };
        match self {
            Self::Direct { surface, config, gpu, frame, at } => {
                let (to, resized) = (corner(&room), *frame != room);
                if resized || *at != Some(to) {
                    overlay.place(to, room.size)?;
                    *at = Some(to);
                }
                if resized {
                    *frame = room;
                    (config.width, config.height) = room.size;
                    surface.configure(&gpu.device, config);
                }
                match perf::time(Phase::Acquire, || surface.get_current_texture()) {
                    wgpu::CurrentSurfaceTexture::Success(next) | wgpu::CurrentSurfaceTexture::Suboptimal(next) => {
                        gpu.present(next, frame, scene, scale)?;
                    }
                    // 跳过这一帧，下一帧再试。
                    wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => presented = false,
                    wgpu::CurrentSurfaceTexture::Outdated => {
                        surface.configure(&gpu.device, config);
                        presented = false;
                    }
                    wgpu::CurrentSurfaceTexture::Lost => return Err("窗口画面已丢失".into()),
                    wgpu::CurrentSurfaceTexture::Validation => return Err("窗口画面无效".into()),
                }
            }
            Self::Layered { picture, off, gpu } => {
                let now = Frame::new(scale);
                if off.frame != now {
                    *picture = Picture::new(now.size)?;
                    *off = Offscreen::new(gpu, now);
                }
                gpu.read(off, scene, scale, |rows| picture.fill(rows))?;
                perf::time(Phase::Present, || picture.put_alpha(overlay, corner(&now), scene.alpha))?;
            }
        }
        let (Self::Direct { gpu, .. } | Self::Layered { gpu, .. }) = self;
        if let Some(e) = gpu.fault() {
            return Err(format!("显卡设备已丢失或出错（{e}）").into());
        }
        Ok(presented)
    }
}

/// 内存中的一张图片，供 UpdateLayeredWindow 使用。BGRA，预乘透明度，从上到下。
pub struct Picture {
    pub(super) size: (u32, u32),
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
}

impl Picture {
    pub(super) fn new(size: (u32, u32)) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.0 as i32,
                biHeight: -(size.1 as i32), // 负数表示从上到下
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        unsafe {
            let dc = CreateCompatibleDC(None);
            let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bitmap) => bitmap,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    return Err(e.into());
                }
            };
            let previous = SelectObject(dc, bitmap.into());
            Ok(Self { size, dc, bitmap, previous, bits: bits.cast() })
        }
    }

    pub(super) fn fill(&mut self, rows: &mut dyn Iterator<Item = &[u8]>) {
        let (width, height) = (self.size.0 as usize * 4, self.size.1 as usize);
        // 安全性：CreateDIBSection 分配了 宽 × 高 × 4 字节，且只有这里访问；先等 GDI 用完。
        let pixels = unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, width * height)
        };
        for (to, from) in pixels.chunks_exact_mut(width).zip(rows) {
            to.copy_from_slice(from);
        }
    }

    pub(super) fn put(&self, overlay: &Overlay, to: POINT) -> Result<()> {
        self.put_alpha(overlay, to, 255)
    }
    pub(super) fn put_alpha(&self, overlay: &Overlay, to: POINT, alpha: u8) -> Result<()> {
        self.put_alpha_hwnd(overlay.hwnd, to, alpha)
    }
    pub(super) fn put_alpha_hwnd(&self, hwnd: windows::Win32::Foundation::HWND, to: POINT, alpha: u8) -> Result<()> {
        let size = SIZE { cx: self.size.0 as i32, cy: self.size.1 as i32 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let from = POINT::default();
        Ok(unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&to),
                Some(&size),
                Some(self.dc),
                Some(&from),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }?)
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}
