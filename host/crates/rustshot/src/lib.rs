//! RustShot shares pixel geometry and colour handling across capture backends.

#[cfg(windows)]
#[macro_use]
pub mod i18n;
#[cfg(windows)]
#[macro_use]
pub mod brand;

mod geometry;
mod pin_color_display;

// Windows modules refer to each other through crate:: paths.
#[cfg(windows)]
include!("windows_engine.rs");

#[cfg(target_os = "macos")]
pub mod macos_capture;

#[cfg(target_os = "macos")]
pub mod macos_editor;

#[cfg(target_os = "macos")]
pub mod macos_pin;

#[cfg(target_os = "macos")]
pub mod macos_record;

#[cfg(target_os = "macos")]
pub mod macos_image_tools;

#[cfg(target_os = "macos")]
#[path = "image_tool_geometry.rs"]
mod image_tool_geometry;
