//! Runtime symbol lookup for interfaces that Apple does not document.
//!
//! Looking up symbols at run time keeps the app usable when a macOS release
//! removes one of them. The affected reading becomes unavailable instead.

use std::{
    ffi::{CStr, c_void},
    mem,
    ptr::NonNull,
};

/// A loaded library that stays loaded for the life of the process.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DynamicLibrary(NonNull<c_void>);

impl DynamicLibrary {
    pub(crate) fn open(path: &CStr) -> Option<Self> {
        // SAFETY: `path` is NUL-terminated. System libraries have no unsafe
        // initializers.
        let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
        NonNull::new(handle).map(Self)
    }

    /// Looks up a function.
    ///
    /// # Safety
    ///
    /// `F` must be the `extern "C"` function pointer type that matches the
    /// symbol.
    pub(crate) unsafe fn function<F: Copy>(self, name: &CStr) -> Option<F> {
        assert_eq!(mem::size_of::<F>(), mem::size_of::<*mut c_void>());
        // SAFETY: The handle is valid because the library is never closed.
        let symbol = NonNull::new(unsafe { libc::dlsym(self.0.as_ptr(), name.as_ptr()) })?;
        // SAFETY: The caller guarantees that `F` matches the symbol. The
        // assertion above guarantees equal sizes.
        Some(unsafe { mem::transmute_copy::<NonNull<c_void>, F>(&symbol) })
    }
}
