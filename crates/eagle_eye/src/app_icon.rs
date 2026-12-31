//! The icons that macOS shows for apps.

use std::{path::Path, sync::Arc};

use gpui_kit::RenderImage;
use image::{Frame, RgbaImage};
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSImage, NSWorkspace};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, CGImageByteOrderInfo,
    CGInterpolationQuality, kCGColorSpaceSRGB,
};
use objc2_foundation::NSString;

/// The size of the small icon in pixels. On a Retina display, a row shows it
/// with 16 points.
const SMALL_SIZE: u32 = 32;
/// The size of the large icon in pixels, for a display size of 32 points.
const LARGE_SIZE: u32 = 64;
const BYTES_PER_PIXEL: usize = 4;

/// The icon of an app in two sizes.
#[derive(Clone, Debug)]
pub struct AppIcon {
    pub small: Arc<RenderImage>,
    pub large: Arc<RenderImage>,
}

/// Returns the path of the app that contains `executable`.
///
/// Many apps contain helper apps. For a helper, the result is the path of the
/// outer app, because people know the icon of that app.
pub fn bundle_path(executable: &str) -> Option<&str> {
    const EXTENSION: &str = ".app";
    let start = executable.find(".app/")?;
    Some(&executable[..start + EXTENSION.len()])
}

/// Loads the icon of the app at `bundle`. Returns `None` if the app does not
/// exist.
///
/// The function can take several milliseconds. Call it on a background thread.
pub fn load(bundle: &str) -> Option<AppIcon> {
    // For a missing file, macOS returns the icon of an empty document.
    if !Path::new(bundle).exists() {
        return None;
    }
    autoreleasepool(|_| {
        // Apple documents that every thread can call `iconForFile`. Only one
        // thread at a time can use the image, so it does not leave this function.
        let image = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(bundle));
        Some(AppIcon {
            small: rasterize(&image, SMALL_SIZE)?,
            large: rasterize(&image, LARGE_SIZE)?,
        })
    })
}

fn rasterize(image: &NSImage, size: u32) -> Option<Arc<RenderImage>> {
    let side = f64::from(size);
    let bounds = CGRect::new(CGPoint::new(0., 0.), CGSize::new(side, side));
    let mut proposed_bounds = bounds;
    // SAFETY: The pointer refers to a local rectangle that outlives the call.
    let source = unsafe {
        image.CGImageForProposedRect_context_hints(&raw mut proposed_bounds, None, None)
    }?;
    // SAFETY: Core Graphics initializes the constant when the app starts.
    let color_space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;

    let mut pixels = RgbaImage::new(size, size);
    let layout = CGImageByteOrderInfo::Order32Little.0 | CGImageAlphaInfo::PremultipliedFirst.0;
    // SAFETY: The buffer has `size` rows with four bytes for each pixel, and it
    // outlives the context.
    let context = unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            size as usize,
            size as usize,
            8,
            size as usize * BYTES_PER_PIXEL,
            Some(&color_space),
            layout,
        )
    }?;
    CGContext::set_interpolation_quality(Some(&context), CGInterpolationQuality::High);
    CGContext::draw_image(Some(&context), bounds, Some(&source));
    drop(context);

    for pixel in pixels.as_chunks_mut().0 {
        remove_premultiplied_alpha(pixel);
    }
    Some(Arc::new(RenderImage::new([Frame::new(pixels)])))
}

/// Core Graphics multiplies the colors by the alpha value. GPUI expects the
/// original colors.
fn remove_premultiplied_alpha(pixel: &mut [u8; BYTES_PER_PIXEL]) {
    let [colors @ .., alpha] = pixel;
    if *alpha == 0 {
        return;
    }
    for color in colors {
        let original = u16::from(*color) * 255 / u16::from(*alpha);
        *color = original.min(255) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_helper_belongs_to_the_outer_app() {
        let helper = "/Applications/A.app/Contents/Frameworks/B.app/Contents/MacOS/B";
        assert_eq!(bundle_path(helper), Some("/Applications/A.app"));
        assert_eq!(bundle_path("/usr/bin/clang"), None);
        assert_eq!(bundle_path("/opt/my.apps/tool"), None);
    }

    #[test]
    fn loads_the_icon_of_an_app() {
        let icon = load("/System/Library/CoreServices/Finder.app").unwrap();
        for (image, size) in [(icon.small, SMALL_SIZE), (icon.large, LARGE_SIZE)] {
            assert_eq!(image.size(0).width.0, size as i32);
            let pixels = image.as_bytes(0).unwrap();
            let (pixels, _) = pixels.as_chunks::<BYTES_PER_PIXEL>();
            assert!(pixels.iter().any(|pixel| pixel[3] == 255));
        }
        assert!(load("/Applications/Missing.app").is_none());
    }

    #[test]
    fn restores_the_original_colors() {
        let mut pixel = [64, 32, 0, 128];
        remove_premultiplied_alpha(&mut pixel);
        assert_eq!(pixel, [127, 63, 0, 128]);

        let mut transparent = [0; 4];
        remove_premultiplied_alpha(&mut transparent);
        assert_eq!(transparent, [0; 4]);
    }
}
