use cat_core::{Character, Outfit, Slot, State, Wardrobe, Worn};
use cat_render::Offscreen;
use image::RgbaImage;
use std::sync::{Mutex, MutexGuard, PoisonError};

pub struct SharedGpu {
    fast: Option<Offscreen>,
    slow: Option<Offscreen>,
}

impl SharedGpu {
    pub fn fast(&mut self) -> &Offscreen {
        self.fast.get_or_insert_with(|| Offscreen::new().unwrap())
    }

    #[allow(dead_code)]
    pub fn pair(&mut self) -> (&Offscreen, &Offscreen) {
        let fast = self.fast.get_or_insert_with(|| Offscreen::new().unwrap());
        let slow = self.slow.get_or_insert_with(|| Offscreen::with_culling(false).unwrap());
        (fast, slow)
    }
}

/// 软件显卡驱动（CI 上的 lavapipe 和 WARP）同时开多个设备时偶尔会崩溃，所以用到显卡的测试依次运行，并复用管线避免重复编译着色器。
pub fn one_at_a_time() -> MutexGuard<'static, SharedGpu> {
    static GPU: Mutex<SharedGpu> = Mutex::new(SharedGpu { fast: None, slow: None });
    GPU.lock().unwrap_or_else(PoisonError::into_inner)
}

#[allow(dead_code)]
pub fn tile(gpu: &Offscreen, c: &Character, state: &State) -> RgbaImage {
    let skin = gpu.load(c).unwrap();
    gpu.still(c, &skin, state, 1.0).unwrap()
}

/// 不透明的部分有几块，忽略零星像素。
#[allow(dead_code)]
pub fn pieces(i: &RgbaImage) -> usize {
    let (w, h) = i.dimensions();
    let mut seen = vec![false; (w * h) as usize];
    let mut count = 0;
    for start in 0..w * h {
        let mut stack = vec![(start % w, start / w)];
        let mut area = 0;
        while let Some((x, y)) = stack.pop() {
            let at = (y * w + x) as usize;
            if seen[at] || i.get_pixel(x, y)[3] < 200 {
                continue;
            }
            seen[at] = true;
            area += 1;
            stack.extend([(x.max(1) - 1, y), (x, y.max(1) - 1), ((x + 1).min(w - 1), y), (x, (y + 1).min(h - 1))]);
        }
        count += (area > 8) as usize;
    }
    count
}

/// 四套穿满六件的搭配，每件服装至少出现一次。
#[allow(dead_code)]
pub fn full_outfits() -> Vec<Outfit> {
    let w = Wardrobe::builtin();
    (0..4)
        .map(|i| {
            let mut o = Outfit::default();
            for s in Slot::ALL {
                let items: Vec<_> = w.in_slot(s).collect();
                o.set(s, Some(Worn::new(&items[i % items.len()].id)));
            }
            o
        })
        .collect()
}
