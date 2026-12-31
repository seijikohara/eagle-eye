//! The app icons that the process table shows.

use std::{collections::HashMap, mem};

use gpui_kit::{AppContext as _, Context};

use crate::app_icon::{self, AppIcon};

/// The icon of a process.
#[derive(Clone, Debug)]
pub enum ProcessIcon {
    /// The process belongs to an app.
    App(AppIcon),
    /// The process belongs to an app, and a background thread loads the icon.
    Loading,
    /// The process does not belong to an app, or the app has no icon.
    Generic,
}

/// Loads each icon once, when a row shows it for the first time.
///
/// GPUI Kit has no access to the icons of the installed apps.
#[derive(Default)]
pub struct AppIcons {
    /// The icons by the path of the app.
    icons: HashMap<String, ProcessIcon>,
    /// The paths of the apps whose icons are not loaded yet.
    queue: Vec<String>,
    is_loading: bool,
}

impl AppIcons {
    /// Returns the icon of the process that runs `executable`.
    pub fn icon(&mut self, executable: Option<&str>, cx: &mut Context<Self>) -> ProcessIcon {
        let Some(bundle) = executable.and_then(app_icon::bundle_path) else {
            return ProcessIcon::Generic;
        };
        if let Some(icon) = self.icons.get(bundle) {
            return icon.clone();
        }
        self.icons.insert(bundle.to_owned(), ProcessIcon::Loading);
        self.queue.push(bundle.to_owned());
        self.load_queue(cx);
        ProcessIcon::Loading
    }

    /// Loads all icons in the queue, and then notifies the observers once.
    fn load_queue(&mut self, cx: &mut Context<Self>) {
        if mem::replace(&mut self.is_loading, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            while let Ok(Some(queue)) = this.update(cx, |this, _| this.take_queue()) {
                let load = cx.background_spawn(async move {
                    queue
                        .into_iter()
                        .map(|bundle| {
                            let icon = app_icon::load(&bundle)
                                .map_or(ProcessIcon::Generic, ProcessIcon::App);
                            (bundle, icon)
                        })
                        .collect::<Vec<_>>()
                });
                let icons = load.await;
                this.update(cx, |this, cx| {
                    this.icons.extend(icons);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    /// Returns the waiting paths, or `None` after the last one.
    fn take_queue(&mut self) -> Option<Vec<String>> {
        self.is_loading = !self.queue.is_empty();
        self.is_loading.then(|| mem::take(&mut self.queue))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    fn a_background_thread_loads_the_icon(cx: &mut TestAppContext) {
        let icons = cx.new(|_| AppIcons::default());
        let icon = |executable: &str, cx: &mut TestAppContext| {
            icons.update(cx, |icons, cx| icons.icon(Some(executable), cx))
        };
        let finder = "/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder";
        let missing = "/Applications/Missing.app/Contents/MacOS/Missing";
        assert!(matches!(icon("/bin/zsh", cx), ProcessIcon::Generic));
        assert!(matches!(icon(finder, cx), ProcessIcon::Loading));
        assert!(matches!(icon(missing, cx), ProcessIcon::Loading));

        cx.run_until_parked();
        assert!(matches!(icon(finder, cx), ProcessIcon::App(_)));
        assert!(matches!(icon(missing, cx), ProcessIcon::Generic));
    }
}
