//! Renders the windows with synthetic data and saves the images.
//!
//! The example uses the headless renderer of GPUI, so it needs no permission to
//! record the screen. The images contain no data of this Mac. Only the icons
//! come from its installed apps.
//!
//! ```sh
//! cargo run --release --example screenshots --features fixtures -- <directory>
//! ```
//!
//! With `--all` after the directory, the example also renders the settings, the
//! alerts, the light and the narrow System Information window, and windows from
//! the smallest size to the size of a 4K display.

use std::{fs::File, io::BufWriter, path::Path, sync::Arc};

use anyhow::{Context as _, Result};
use eagle_eye::{
    actions,
    assets::Assets,
    fixtures,
    monitor::Monitor,
    process_list::Column,
    settings::{LineShape, Settings},
    theme,
    ui::{
        Workspace,
        information::{self, InformationWindow},
    },
    window_frame::{MIN_SIZE, PREFERRED_SIZE},
};
use gpui_kit::{
    Action, AnyWindowHandle, AppContext as _, HeadlessAppContext, Modifiers, Pixels, Point, Size,
    Task, WindowAppearance, base::Root, point, px, size,
};
use image::{
    DynamicImage,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};

/// The number of seconds of recorded data.
const SECONDS: u64 = 900;

/// Windows that fill common displays.
const FULL_HD: Size<Pixels> = size(px(1_920.), px(1_050.));
const QUAD_HD: Size<Pixels> = size(px(2_560.), px(1_410.));
const ULTRA_HD: Size<Pixels> = size(px(3_840.), px(2_130.));

/// A System Information window with a single column.
const NARROW: Size<Pixels> = size(px(480.), px(736.));

/// The button that shows the settings of the alerts in the smallest window.
const ALERT_SETTINGS: Point<Pixels> = point(px(738.), px(72.));

/// The number of background services in the additional images.
const SERVICES: usize = 400;

struct Scene {
    name: &'static str,
    appearance: WindowAppearance,
    size: Size<Pixels>,
    settings: Settings,
    /// The number of background services in addition to the usual processes.
    services: usize,
    actions: Vec<Box<dyn Action>>,
    /// A pointer position, as a share of the window size.
    pointer: Option<(f32, f32)>,
    /// A place that receives a click after the actions.
    click: Option<Point<Pixels>>,
}

impl Scene {
    fn new(name: &'static str, appearance: WindowAppearance) -> Self {
        Self {
            name,
            appearance,
            size: PREFERRED_SIZE,
            settings: Settings::default(),
            services: 0,
            actions: Vec::new(),
            pointer: None,
            click: None,
        }
    }
}

fn main() -> Result<()> {
    let mut arguments = std::env::args().skip(1);
    let directory = arguments
        .next()
        .context("Pass the directory for the images")?;
    let directory = Path::new(&directory);
    let is_complete = arguments.any(|argument| argument == "--all");
    let mut scenes = vec![
        Scene::new("dashboard-dark", WindowAppearance::Dark),
        Scene::new("dashboard-light", WindowAppearance::Light),
        Scene {
            pointer: Some((0.3, 0.2)),
            ..Scene::new("crosshair-dark", WindowAppearance::Dark)
        },
        Scene {
            actions: vec![
                Box::new(actions::SortBy(Column::Memory)),
                Box::new(actions::ToggleTree),
                Box::new(actions::SelectNext),
                Box::new(actions::SelectNext),
            ],
            ..Scene::new("process-dark", WindowAppearance::Dark)
        },
        Scene {
            actions: std::iter::repeat_with(|| Box::new(actions::StepBack) as Box<dyn Action>)
                .take(80)
                .collect(),
            ..Scene::new("history-light", WindowAppearance::Light)
        },
    ];
    if is_complete {
        scenes.push(Scene {
            settings: Settings {
                lines: LineShape::Curved,
                ..Settings::default()
            },
            actions: vec![
                Box::new(actions::ShorterRange),
                Box::new(actions::ToggleSettings),
            ],
            ..Scene::new("settings-dark", WindowAppearance::Dark)
        });
        scenes.push(Scene {
            size: MIN_SIZE,
            actions: vec![Box::new(actions::ToggleSettings)],
            click: Some(ALERT_SETTINGS),
            ..Scene::new("settings-alerts-light", WindowAppearance::Light)
        });
        scenes.push(Scene {
            actions: vec![Box::new(actions::ToggleAlerts)],
            ..Scene::new("alerts-light", WindowAppearance::Light)
        });
        let selection = || -> Vec<Box<dyn Action>> {
            vec![Box::new(actions::ToggleTree), Box::new(actions::SelectNext)]
        };
        for (name, appearance, size, actions) in [
            ("small-dark", WindowAppearance::Dark, MIN_SIZE, vec![]),
            ("full-hd-dark", WindowAppearance::Dark, FULL_HD, vec![]),
            ("quad-hd-light", WindowAppearance::Light, QUAD_HD, vec![]),
            (
                "quad-hd-process-dark",
                WindowAppearance::Dark,
                QUAD_HD,
                selection(),
            ),
            ("ultra-hd-dark", WindowAppearance::Dark, ULTRA_HD, vec![]),
            (
                "ultra-hd-process-light",
                WindowAppearance::Light,
                ULTRA_HD,
                selection(),
            ),
        ] {
            scenes.push(Scene {
                size,
                services: SERVICES,
                actions,
                ..Scene::new(name, appearance)
            });
        }
    }
    for scene in scenes {
        render(&scene, directory).with_context(|| format!("Failed to render {}", scene.name))?;
    }
    let mut scenes = vec![(
        "information-dark",
        WindowAppearance::Dark,
        information::PREFERRED_SIZE,
    )];
    if is_complete {
        scenes.push((
            "information-light",
            WindowAppearance::Light,
            information::PREFERRED_SIZE,
        ));
        scenes.push(("information-narrow-dark", WindowAppearance::Dark, NARROW));
    }
    for (name, appearance, size) in scenes {
        render_information(name, appearance, size, directory)
            .with_context(|| format!("Failed to render {name}"))?;
    }
    Ok(())
}

/// Creates an app without a display.
fn app() -> HeadlessAppContext {
    let text_system = gpui_kit::platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(Assets), || {
        gpui_kit::platform::current_headless_renderer()
    });
    cx.update(|cx| {
        eagle_eye::init(cx);
        // The images show the end of each animation.
        cx.set_reduce_motion(true);
    });
    cx
}

fn render_information(
    name: &str,
    appearance: WindowAppearance,
    size: Size<Pixels>,
    directory: &Path,
) -> Result<()> {
    let mut cx = app();
    let window = cx.open_window(size, |window, cx| {
        let content =
            cx.new(|cx| InformationWindow::new(|_| Task::ready(fixtures::readings()), window, cx));
        cx.new(|cx| Root::new(content, window, cx))
    })?;
    cx.run_until_parked();
    // GPUI announces the appearance of a new window, which replaces the theme.
    cx.update(|cx| theme::apply(appearance, cx));
    save(&mut cx, window.into(), name, directory)
}

fn render(scene: &Scene, directory: &Path) -> Result<()> {
    let mut cx = app();
    let window = cx.open_window(scene.size, |window, cx| {
        let monitor = cx.new(|_| {
            let snapshots =
                (0..SECONDS).map(|second| fixtures::busy_snapshot(second, scene.services));
            Monitor::with_recording(fixtures::host(), snapshots)
        });
        monitor.update(cx, |monitor, cx| {
            monitor.change_settings(scene.settings, cx)
        });
        let workspace = cx.new(|cx| Workspace::new(monitor, window, cx));
        cx.new(|cx| Root::new(workspace, window, cx))
    })?;
    cx.run_until_parked();
    // GPUI announces the appearance of a new window, which replaces the theme.
    cx.update(|cx| theme::apply(scene.appearance, cx));
    for action in &scene.actions {
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            window.dispatch_action(action.boxed_clone(), cx);
        })?;
        cx.run_until_parked();
    }
    if let Some(position) = scene.click {
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            let press = gpui_kit::MouseDownEvent {
                position,
                click_count: 1,
                ..gpui_kit::MouseDownEvent::default()
            };
            let release = gpui_kit::MouseUpEvent {
                position,
                click_count: 1,
                ..gpui_kit::MouseUpEvent::default()
            };
            window.dispatch_event(gpui_kit::PlatformInput::MouseDown(press), cx);
            window.dispatch_event(gpui_kit::PlatformInput::MouseUp(release), cx);
        })?;
        cx.run_until_parked();
    }
    if let Some((x, y)) = scene.pointer {
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            let position = point(scene.size.width * x, scene.size.height * y);
            let event = gpui_kit::MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: Modifiers::default(),
            };
            window.dispatch_event(gpui_kit::PlatformInput::MouseMove(event), cx);
        })?;
        cx.run_until_parked();
    }
    // The first frame requests the app icons, and the second frame shows them.
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))?;
    cx.run_until_parked();
    save(&mut cx, window.into(), scene.name, directory)
}

/// Draws the window and writes the image.
fn save(
    cx: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    name: &str,
    directory: &Path,
) -> Result<()> {
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))?;
    let path = directory.join(format!("{name}.png"));
    // The window is opaque, so the image needs no transparency.
    let image = DynamicImage::from(cx.capture_screenshot(window)?).into_rgb8();
    let file = BufWriter::new(File::create(&path)?);
    image.write_with_encoder(PngEncoder::new_with_quality(
        file,
        CompressionType::Best,
        FilterType::Adaptive,
    ))?;
    println!("{}", path.display());
    Ok(())
}
