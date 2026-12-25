//! The views of the window.

mod app_icons;
mod components;
mod crosshair;
pub mod layout;
mod panel;
mod plot;
mod process_table;
mod scroller;
pub mod text_input;
mod timeline;
mod title_bar;
mod workspace;

pub use workspace::Workspace;

#[cfg(test)]
mod tests;
