//! 预乘 RGBA 位图 → `CGImage` 与无隐式动画的 `CALayer` 内容更新辅助。
use objc2::runtime::AnyObject;
use objc2_core_foundation::{CFData, CFRetained};
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo,
};
use objc2_quartz_core::{CALayer, CATransaction};

/// 将预乘 RGBA8 像素数据（`tiny_skia::Pixmap` / `cat_effects` 输出，零字节交换）包装为 `CGImage`。
pub fn rgba_to_cgimage(rgba: &[u8], width: u32, height: u32) -> Option<CFRetained<CGImage>> {
    let w = width as usize;
    let h = height as usize;
    let bytes_per_row = w.checked_mul(4)?;
    if w == 0 || h == 0 || rgba.len() < bytes_per_row.checked_mul(h)? {
        return None;
    }
    let cf_data = CFData::from_bytes(&rgba[..bytes_per_row * h]);
    let provider = CGDataProvider::with_cf_data(Some(&cf_data))?;
    let space = CGColorSpace::new_device_rgb()?;
    // 内存序为 [R, G, B, A]（预乘 Alpha），对应 32Big + PremultipliedLast，无需做 R/B 通道交换。
    let bitmap_info = CGBitmapInfo(CGImageByteOrderInfo::Order32Big.0 | CGImageAlphaInfo::PremultipliedLast.0);
    unsafe {
        CGImage::new(
            w,
            h,
            8,
            32,
            bytes_per_row,
            Some(&space),
            bitmap_info,
            Some(&provider),
            std::ptr::null(),
            true,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
}

/// 在关闭 CoreAnimation 隐式补间动画的事务内更新图层属性。
pub fn without_actions(f: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    f();
    CATransaction::commit();
}

/// 将 `CGImage` 直接设为 `CALayer.contents`（CoreGraphics ↔ Objective-C 免费桥接）。
pub fn set_layer_image(layer: &CALayer, image: &CGImage) {
    let obj = unsafe { &*(std::ptr::from_ref(image).cast::<AnyObject>()) };
    unsafe { layer.setContents(Some(obj)) };
}
