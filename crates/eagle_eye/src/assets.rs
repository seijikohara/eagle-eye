//! Icons that are part of the executable.

use std::borrow::Cow;

use gpui_kit::{AssetSource, SharedString};

/// Defines the icons and the files that contain them.
macro_rules! icons {
    ($($name:ident => $file:literal),+ $(,)?) => {
        /// An icon of the user interface.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Icon {
            $($name),+
        }

        impl Icon {
            const FILES: &[(&str, &[u8])] = &[
                $(($file, include_bytes!(concat!("../assets/", $file)))),+
            ];

            pub fn path(self) -> SharedString {
                match self {
                    $(Self::$name => $file.into()),+
                }
            }
        }
    };
}

icons! {
    ArrowDown => "icons/arrow-down.svg",
    ArrowUp => "icons/arrow-up.svg",
    Bell => "icons/bell.svg",
    Check => "icons/check.svg",
    ChevronDown => "icons/chevron-down.svg",
    ChevronRight => "icons/chevron-right.svg",
    Close => "icons/close.svg",
    Command => "icons/command.svg",
    Pause => "icons/pause.svg",
    Play => "icons/play.svg",
    Search => "icons/search.svg",
    Settings => "icons/settings.svg",
    Tree => "icons/tree.svg",
    Warning => "icons/warning.svg",
}

/// Supplies the embedded files to GPUI.
#[derive(Clone, Copy, Debug)]
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        Ok(Icon::FILES
            .iter()
            .find(|(file, _)| *file == path)
            .map(|&(_, content)| Cow::Borrowed(content)))
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        Ok(Icon::FILES
            .iter()
            .filter(|(file, _)| file.starts_with(path))
            .map(|&(file, _)| file.into())
            .collect())
    }
}
