//! The views of the windows.

mod app_icons;
mod components;
mod crosshair;
mod export_dialog;
mod fact_list;
pub mod information;
mod inspector;
pub mod layout;
mod legend;
mod panel;
mod plot;
mod process_row;
mod process_table;
mod scroller;
mod termination;
mod text;
pub mod text_input;
mod timeline;
mod title_bar;
mod workspace;

pub use workspace::{Workspace, has_main_window, show_settings};

#[cfg(test)]
mod tests;
