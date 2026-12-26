//! Read-only access to the I/O Registry.

use std::{collections::HashMap, ffi::CStr};

use objc2_core_foundation::{
    CFArray, CFBoolean, CFData, CFDictionary, CFNumber, CFRetained, CFString, CFType,
};
use objc2_io_kit::{
    IOIteratorNext, IOObjectRelease, IORegistryEntryCreateCFProperty, IORegistryEntryFromPath,
    IORegistryEntryGetChildIterator, IORegistryEntryGetRegistryEntryID,
    IORegistryEntrySearchCFProperty, IOServiceGetMatchingServices, IOServiceMatching,
    io_iterator_t, io_registry_entry_t, kIOMainPortDefault, kIORegistryIterateParents,
    kIORegistryIterateRecursively,
};

/// The plane that shows which driver serves which device.
pub(crate) const SERVICE_PLANE: &CStr = c"IOService";

/// A registry dictionary with string keys.
pub(crate) type Properties = CFDictionary<CFString, CFType>;

/// A registry entry that releases its kernel reference on drop.
#[derive(Debug)]
pub(crate) struct Entry(io_registry_entry_t);

impl Drop for Entry {
    fn drop(&mut self) {
        IOObjectRelease(self.0);
    }
}

impl Entry {
    /// Returns every service that matches `class`, or `None` if the kernel does
    /// not list them.
    pub(crate) fn matching(class: &CStr) -> Option<Entries> {
        let mut iterator: io_iterator_t = 0;
        // SAFETY: `class` is NUL-terminated, and `iterator` is writable. The
        // matching dictionary passes straight to the call that consumes it.
        let status = unsafe {
            let matching = IOServiceMatching(class.as_ptr())
                .map(|matching| CFRetained::cast_unchecked::<CFDictionary>(matching));
            IOServiceGetMatchingServices(kIOMainPortDefault, matching, &raw mut iterator)
        };
        (status == 0).then_some(Entries(iterator))
    }

    /// Returns the entry at `path`, such as `IODeviceTree:/cpus`.
    pub(crate) fn at_path(path: &CStr) -> Option<Self> {
        let mut buffer = [0; 512];
        copy_name(path, &mut buffer)?;
        // SAFETY: `buffer` holds a NUL-terminated path of the required size.
        let entry =
            unsafe { IORegistryEntryFromPath(kIOMainPortDefault, buffer.as_mut_ptr().cast()) };
        (entry != 0).then_some(Self(entry))
    }

    /// Returns the direct children of this entry in `plane`, or `None` if the
    /// kernel does not list them.
    pub(crate) fn children(&self, plane: &CStr) -> Option<Entries> {
        let mut iterator: io_iterator_t = 0;
        let mut name = [0; 128];
        copy_name(plane, &mut name)?;
        // SAFETY: `name` is a NUL-terminated `io_name_t`, and `iterator` is
        // writable.
        let status = unsafe {
            IORegistryEntryGetChildIterator(self.0, name.as_mut_ptr().cast(), &raw mut iterator)
        };
        (status == 0).then_some(Entries(iterator))
    }

    /// Returns an identifier that is unique until the next restart.
    fn id(&self) -> Option<u64> {
        let mut id = 0;
        // SAFETY: `id` is writable.
        let status = unsafe { IORegistryEntryGetRegistryEntryID(self.0, &raw mut id) };
        (status == 0).then_some(id)
    }

    fn property(&self, key: &'static str) -> Option<CFRetained<CFType>> {
        let key = CFString::from_static_str(key);
        // SAFETY: A missing allocator selects the default allocator.
        unsafe { IORegistryEntryCreateCFProperty(self.0, Some(&key), None, 0) }
    }

    /// Returns an integer, or `None` if `T` cannot hold it.
    pub(crate) fn integer<T: TryFrom<i64>>(&self, key: &'static str) -> Option<T> {
        to_integer(self.property(key)?)
    }

    pub(crate) fn boolean(&self, key: &'static str) -> Option<bool> {
        Some(self.property(key)?.downcast_ref::<CFBoolean>()?.as_bool())
    }

    pub(crate) fn string(&self, key: &'static str) -> Option<String> {
        Some(self.property(key)?.downcast_ref::<CFString>()?.to_string())
    }

    pub(crate) fn data(&self, key: &'static str) -> Option<Vec<u8>> {
        Some(self.property(key)?.downcast_ref::<CFData>()?.to_vec())
    }

    /// Returns a text of the device tree, which stores it as bytes.
    pub(crate) fn device_tree_text(&self, key: &'static str) -> Option<String> {
        parse_device_tree_text(&self.data(key)?)
    }

    pub(crate) fn dictionary(&self, key: &'static str) -> Option<CFRetained<Properties>> {
        into_properties(self.property(key)?)
    }

    /// Returns a dictionary of this entry or of its closest ancestor.
    pub(crate) fn inherited_dictionary(&self, key: &'static str) -> Option<CFRetained<Properties>> {
        let mut plane = [0; 128];
        copy_name(SERVICE_PLANE, &mut plane)?;
        let key = CFString::from_static_str(key);
        // SAFETY: `plane` is a NUL-terminated `io_name_t`. A missing allocator
        // selects the default allocator.
        let value = unsafe {
            IORegistryEntrySearchCFProperty(
                self.0,
                plane.as_mut_ptr().cast(),
                Some(&key),
                None,
                kIORegistryIterateRecursively | kIORegistryIterateParents,
            )
        };
        into_properties(value?)
    }

    pub(crate) fn dictionaries(&self, key: &'static str) -> Vec<CFRetained<Properties>> {
        let Some(array) = self
            .property(key)
            .and_then(|value| value.downcast::<CFArray>().ok())
        else {
            return Vec::new();
        };
        // SAFETY: Every element of a Core Foundation property list is a
        // `CFType`.
        let array = unsafe { CFRetained::cast_unchecked::<CFArray<CFType>>(array) };
        array.iter().filter_map(into_properties).collect()
    }
}

/// An owned iterator over registry entries. It is zero if there are none.
#[derive(Debug)]
pub(crate) struct Entries(io_iterator_t);

impl Iterator for Entries {
    type Item = Entry;

    fn next(&mut self) -> Option<Entry> {
        if self.0 == 0 {
            return None;
        }
        let entry = IOIteratorNext(self.0);
        (entry != 0).then_some(Entry(entry))
    }
}

impl Drop for Entries {
    fn drop(&mut self) {
        if self.0 != 0 {
            IOObjectRelease(self.0);
        }
    }
}

/// The entries of an iterator, with a value for each entry.
///
/// A new iterator returns all entries again. The identifiers show which of them
/// are already known.
#[derive(Debug)]
pub(crate) struct KnownEntries<T>(HashMap<u64, (Entry, T)>);

impl<T> KnownEntries<T> {
    pub(crate) fn new() -> Self {
        Self(HashMap::new())
    }

    /// Replaces the entries. Calls `describe` only for entries that are new.
    /// Skips entries that no longer exist.
    pub(crate) fn update(&mut self, current: Entries, mut describe: impl FnMut(&Entry) -> T) {
        let mut known = std::mem::take(&mut self.0);
        self.0.reserve(known.len());
        for entry in current {
            let Some(id) = entry.id() else {
                continue;
            };
            let entry = known.remove(&id).unwrap_or_else(|| {
                let value = describe(&entry);
                (entry, value)
            });
            self.0.insert(id, entry);
        }
    }

    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = (&Entry, &mut T)> {
        self.0.values_mut().map(|(entry, value)| (&*entry, value))
    }
}

/// Reads an integer from a registry dictionary. Returns `None` if `T` cannot
/// hold it.
pub(crate) fn integer<T: TryFrom<i64>>(properties: &Properties, key: &'static str) -> Option<T> {
    to_integer(properties.get(&CFString::from_static_str(key))?)
}

fn to_integer<T: TryFrom<i64>>(value: CFRetained<CFType>) -> Option<T> {
    T::try_from(value.downcast_ref::<CFNumber>()?.as_i64()?).ok()
}

/// Reads a string from a registry dictionary.
pub(crate) fn string(properties: &Properties, key: &'static str) -> Option<String> {
    let value = properties.get(&CFString::from_static_str(key))?;
    Some(value.downcast_ref::<CFString>()?.to_string())
}

fn into_properties(value: CFRetained<CFType>) -> Option<CFRetained<Properties>> {
    let dictionary = value.downcast::<CFDictionary>().ok()?;
    // SAFETY: Registry dictionaries always use strings as keys, and every
    // property list value is a `CFType`.
    Some(unsafe { CFRetained::cast_unchecked::<Properties>(dictionary) })
}

/// Returns the text in front of the terminator, or `None` if it is empty or not
/// a text.
fn parse_device_tree_text(bytes: &[u8]) -> Option<String> {
    let text = CStr::from_bytes_until_nul(bytes).ok()?.to_str().ok()?;
    (!text.is_empty()).then(|| text.to_owned())
}

/// Copies `text` and its terminator into a fixed-size C buffer.
fn copy_name(text: &CStr, buffer: &mut [u8]) -> Option<()> {
    let bytes = text.to_bytes_with_nul();
    buffer.get_mut(..bytes.len())?.copy_from_slice(bytes);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_an_integer_outside_the_range_of_the_type() {
        let key = CFString::from_static_str("value");
        let value: CFRetained<CFType> = CFNumber::new_i64(-1).into();
        let properties = CFDictionary::from_slices(&[&*key], &[&*value]);
        assert_eq!(integer::<i64>(&properties, "value"), Some(-1));
        assert_eq!(integer::<u32>(&properties, "value"), None);
        assert_eq!(integer::<i64>(&properties, "missing"), None);
    }

    #[test]
    fn reads_only_a_terminated_text_from_the_device_tree() {
        let text = parse_device_tree_text;
        assert_eq!(text(b"LPDDR5\0\0\0").as_deref(), Some("LPDDR5"));
        assert_eq!(text(b"LPDDR5"), None);
        assert_eq!(text(b"\0"), None);
        assert_eq!(text(b"\xff\0"), None);
    }
}
