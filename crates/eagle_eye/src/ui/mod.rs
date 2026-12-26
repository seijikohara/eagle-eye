//! The views of the window.

mod app_icons;
mod components;
mod crosshair;
mod fact_list;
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

pub use workspace::Workspace;

#[cfg(test)]
mod tests;
