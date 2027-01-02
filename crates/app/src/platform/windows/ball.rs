use super::{present::Picture, scale_at, Overlay, Result};
use crate::redraw::{yarn_look, LastDrawn};
use cat_effects::{WorkArea, Yarn, YarnInput};
use windows::Win32::Foundation::POINT;

pub struct Ball {
    pub yarn: Yarn,
    /// 球所在屏幕的可用范围。
    pub area: WorkArea,
    pub(super) window: Overlay,
    image: Option<Picture>,
    drawn: LastDrawn<(i32, i32, u32, u64)>,
}
impl Ball {
    pub fn new() -> Result<Self> {
        Ok(Self {
            yarn: Yarn::new(),
            area: WorkArea::new(0., 0., 0., 0.),
            window: Overlay::ball()?,
            image: None,
            drawn: LastDrawn::new(),
        })
    }
    pub fn suspend(&mut self) {
        self.drawn.forget();
        self.window.show(false);
    }
    pub fn hide(&mut self) {
        self.yarn.remove();
        self.suspend();
    }
    /// 放在 `at` 旁边不动，或收起。
    pub fn toggle(&mut self, at: POINT, scale: f64) {
        if self.yarn.is_present() {
            self.hide();
        } else {
            self.yarn.toss_with_velocity(f64::from(at.x) + 160. * scale, at.y.into(), 0., 0., scale);
        }
    }
    pub fn step(&mut self, at: POINT, held: bool, just_pressed: bool, dt: f64) -> Result<()> {
        if !self.yarn.is_present() {
            return Ok(());
        }
        let (x, y) = self.yarn.position();
        let center = if self.yarn.is_grabbed() { at } else { POINT { x: x.round() as i32, y: y.round() as i32 } };
        let scale = scale_at(center);
        if self.image.is_none() && super::fault::on("props") {
            return Err("测试：工作区不可用".into());
        }
        let r = super::desktop::work_area(center)?;
        let work_area = WorkArea::new(r.left.into(), r.top.into(), r.right.into(), r.bottom.into());
        self.area = work_area;
        self.yarn.step(&YarnInput {
            cursor_x: at.x.into(),
            cursor_y: at.y.into(),
            held,
            just_pressed,
            dt,
            scale,
            work_area,
        });
        // 停住后画面和位置都不变，窗口会一直保留上次的内容。
        if !self.drawn.changed(yarn_look(&self.yarn, scale)) {
            return Ok(());
        }
        let mut image = self.yarn.render(scale as f32, Default::default());
        for pixel in image.data.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let size = (image.width, image.height);
        if self.image.as_ref().is_none_or(|p| p.size != size) {
            self.image = Some(Picture::new(size)?);
        }
        let picture = self.image.as_mut().unwrap();
        picture.fill(&mut image.data.chunks_exact(size.0 as usize * 4));
        let (x, y) = self.yarn.position();
        picture.put(
            &self.window,
            POINT { x: x.round() as i32 - size.0 as i32 / 2, y: y.round() as i32 - size.1 as i32 / 2 },
        )?;
        self.window.show(true);
        Ok(())
    }
}
