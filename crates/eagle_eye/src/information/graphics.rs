//! The features of the GPU.

use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice as _, MTLGPUFamily};

/// The number before the first Apple family, `MTLGPUFamilyApple1`.
const APPLE_FAMILIES: isize = 1_000;
/// `MTLGPUFamilyMetal3` is the first family with the version of Metal in its
/// name.
const METAL_3_FAMILY: isize = 5_001;
/// More families than Apple defines. A GPU does not support an unknown family.
const FAMILY_LIMIT: isize = 30;

/// The features that apps can use on the GPU.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Graphics {
    /// The latest version of Metal that the GPU supports.
    pub metal_version: Option<isize>,
    /// The number of the latest Apple GPU family that the GPU supports.
    pub family: Option<isize>,
}

/// Returns the features of the GPU. The first call can take 0.1 seconds.
pub fn read() -> Graphics {
    let Some(device) = MTLCreateSystemDefaultDevice() else {
        return Graphics::default();
    };
    let latest = |first: isize| {
        (0..FAMILY_LIMIT)
            .rev()
            .find(|offset| device.supportsFamily(MTLGPUFamily(first + offset)))
    };
    Graphics {
        metal_version: latest(METAL_3_FAMILY).map(|offset| offset + 3),
        family: latest(APPLE_FAMILIES + 1).map(|offset| offset + 1),
    }
}
