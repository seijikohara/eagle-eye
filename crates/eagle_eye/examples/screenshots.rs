//! Renders the window with synthetic data and saves the images.
//!
//! The example uses the headless renderer of GPUI. It needs no permission to
//! record the screen, and the images contain no information about this Mac.
//!
//! ```sh
//! cargo run --release --example screenshots --features fixtures -- <directory>
//! ```

use std::{path::Path, sync::Arc};

use anyhow::{Context as _, Result};
use eagle_eye::{
    actions, assets::Assets, fixtures, monitor::Monitor, resource::Resource, theme::Theme,
    ui::Workspace,
};
use gpui::{Action, AppContext as _, HeadlessAppContext, Modifiers, Pixels, Size, point, px, size};

/// The number of seconds of recorded data.
const SECONDS: u64 = 900;

struct Scene {
    name: &'static str,
    theme: fn() -> Theme,
    focus: Resource,
    size: Size<Pixels>,
    actions: Vec<Box<dyn Action>>,
    /// A pointer position, as a share of the window size.
    pointer: Option<(f32, f32)>,
}

impl Scene {
    fn new(name: &'static str, theme: fn() -> Theme, focus: Resource) -> Self {
        Self {
            name,
            theme,
            focus,
            size: size(px(1_240.), px(840.)),
            actions: Vec::new(),
            pointer: None,
        }
    }
}

fn main() -> Result<()> {
    let directory = std::env::args()
        .nth(1)
        .context("Pass the directory for the images")?;
    let scenes = [
        Scene {
            pointer: Some((0.55, 0.35)),
            ..Scene::new("cpu-dark", Theme::dark, Resource::Cpu)
        },
        Scene::new("cpu-light", Theme::light, Resource::Cpu),
        Scene {
            actions: vec![
                Box::new(actions::ToggleTree),
                Box::new(actions::SelectNext),
                Box::new(actions::SelectNext),
            ],
            ..Scene::new("memory-dark", Theme::dark, Resource::Memory)
        },
        Scene::new("gpu-dark", Theme::dark, Resource::Gpu),
        Scene::new("network-light", Theme::light, Resource::Network),
        Scene {
            actions: vec![Box::new(actions::ToggleAlerts)],
            ..Scene::new("disk-dark", Theme::dark, Resource::Disk)
        },
        Scene {
            actions: std::iter::repeat_with(|| Box::new(actions::StepBack) as Box<dyn Action>)
                .take(80)
                .collect(),
            ..Scene::new("energy-light", Theme::light, Resource::Energy)
        },
        Scene {
            size: size(px(920.), px(640.)),
            actions: vec![Box::new(actions::SelectNext)],
            ..Scene::new("small-dark", Theme::dark, Resource::Cpu)
        },
    ];
    for scene in scenes {
        render(&scene, Path::new(&directory))
            .with_context(|| format!("Failed to render {}", scene.name))?;
    }
    Ok(())
}

fn render(scene: &Scene, directory: &Path) -> Result<()> {
    let text_system = gpui_platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(Assets), || {
        gpui_platform::current_headless_renderer()
    });
    cx.update(|cx| {
        cx.set_global((scene.theme)());
        actions::init(cx);
    });
    let window = cx.open_window(scene.size, |window, cx| {
        let monitor = cx.new(|_| {
            Monitor::with_recording(fixtures::host(), (0..SECONDS).map(fixtures::snapshot))
        });
        monitor.update(cx, |monitor, cx| monitor.set_focus(scene.focus, cx));
        cx.new(|cx| Workspace::new(monitor, window, cx))
    })?;
    cx.run_until_parked();
    // GPUI announces the appearance of a new window, which replaces the theme.
    cx.update(|cx| cx.set_global((scene.theme)()));
    for action in &scene.actions {
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            window.dispatch_action(action.boxed_clone(), cx);
        })?;
        cx.run_until_parked();
    }
    if let Some((x, y)) = scene.pointer {
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            let position = point(scene.size.width * x, scene.size.height * y);
            let event = gpui::MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: Modifiers::default(),
            };
            window.dispatch_event(gpui::PlatformInput::MouseMove(event), cx);
        })?;
        cx.run_until_parked();
    }
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))?;
    let path = directory.join(format!("{}.png", scene.name));
    cx.capture_screenshot(window.into())?.save(&path)?;
    println!("{}", path.display());
    Ok(())
}
