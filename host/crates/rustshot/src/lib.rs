//! RustShot shares pixel geometry and colour handling across capture backends.

#[cfg(any(windows, target_os = "macos"))]
#[macro_use]
pub mod i18n;
#[cfg(windows)]
#[macro_use]
pub mod brand;

mod geometry;
#[cfg(any(windows, target_os = "macos"))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod annotation_tool;
#[cfg(any(windows, target_os = "macos", test))]
mod highlighter_blend;
#[cfg(any(windows, target_os = "macos"))]
mod text_typography;
#[cfg(any(windows, target_os = "macos"))]
mod parameter_values;
#[cfg(target_os = "macos")]
#[allow(dead_code)] // AppKit needs one target. GPUI can also bind legacy documents.
mod watermark_edit;
#[cfg(all(target_os = "macos", test))]
mod watermark_edit_tests;
#[cfg(target_os = "macos")]
#[allow(dead_code)] // The native field editor owns its marked range and selection.
mod watermark_input;
#[cfg(any(target_os = "macos", all(windows, test)))]
mod macos_watermark_input;
#[cfg(target_os = "macos")]
#[allow(dead_code)] // GPUI also uses effect selection, cursors and text panels.
mod interaction;
#[cfg(any(target_os = "macos", all(windows, test)))]
mod macos_editor_wheel;
#[cfg(target_os = "macos")]
mod macos_editor_smooth;
#[cfg(target_os = "macos")]
mod pencil;
#[cfg(target_os = "macos")]
#[allow(dead_code)] // GPUI uses the additional shape and flattening helpers.
mod vector_path;
#[cfg(target_os = "macos")]
mod arrow_geometry;
#[cfg(any(target_os = "macos", all(windows, test)))]
mod macos_arrow;
#[cfg(any(windows, target_os = "macos"))]
mod spotlight_contours;
#[cfg(any(windows, target_os = "macos"))]
mod polyline_vertices;
#[cfg(target_os = "macos")]
mod macos_corners;
#[cfg(target_os = "macos")]
mod macos_pointer;
mod pin_color_display;
#[cfg(any(windows, target_os = "macos", test))]
mod pointer_math;
#[cfg(any(windows, target_os = "macos", test))]
mod rectangle_corners;

#[cfg(any(windows, target_os = "macos"))]
mod toolbar_defaults;
#[cfg(any(windows, target_os = "macos"))]
mod image_commands;
#[cfg(target_os = "macos")]
mod toolbar_icons;
#[cfg(any(windows, target_os = "macos"))]
pub use toolbar_icons::{icon_asset, ICON_ASSET_PATHS};
#[cfg(any(windows, target_os = "macos"))]
mod toolbar_popup;
#[cfg(any(windows, target_os = "macos"))]
mod toolbar_primary;
#[cfg(any(windows, target_os = "macos"))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod ui_palette;

#[cfg(any(windows, target_os = "macos"))]
mod ocr_sensitive_formats;
#[cfg(any(target_os = "macos", all(windows, test)))]
mod macos_pin_ocr;
#[cfg(any(target_os = "macos", all(windows, test)))]
mod macos_pin_paragraph;
#[cfg(any(target_os = "macos", all(windows, test)))]
mod macos_pin_title;
#[cfg(any(windows, target_os = "macos"))]
mod pin_title_rules;
#[cfg(any(windows, target_os = "macos"))]
mod pin_fit;
#[cfg(any(windows, target_os = "macos"))]
mod pin_group_visibility;

#[cfg(any(windows, target_os = "macos"))]
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[cfg(any(windows, target_os = "macos"))]
mod capture_image;
#[cfg(target_os = "macos")]
use capture_image as capture;
#[cfg(any(windows, target_os = "macos"))]
mod crop_mask;
#[cfg(any(windows, target_os = "macos"))]
mod crop_resize;
#[cfg(any(windows, target_os = "macos"))]
mod image_tools;
#[cfg(any(windows, target_os = "macos"))]
pub mod local_fill;
#[cfg(all(test, any(windows, target_os = "macos")))]
mod local_fill_tests;
#[cfg(any(windows, target_os = "macos"))]
mod region_stitch;
#[cfg(any(windows, target_os = "macos"))]
mod seam_alignment;
#[cfg(any(windows, target_os = "macos"))]
mod selection_size;
#[cfg(any(windows, target_os = "macos"))]
mod selection_rotation;
#[cfg(target_os = "macos")]
mod selection_wheel;
#[cfg(target_os = "macos")]
#[allow(dead_code)] // The Windows editor also uses the preset store and preview overlays.
mod selection_finish;
#[cfg(any(windows, target_os = "macos"))]
mod finish_picker;
#[cfg(target_os = "macos")]
mod capture_selection_bar_layout;
#[cfg(any(target_os = "macos", all(windows, test)))]
mod macos_finish;
#[cfg(any(windows, target_os = "macos"))]
mod shape_draft;
#[cfg(any(windows, target_os = "macos"))]
mod stitch;
#[cfg(any(windows, target_os = "macos"))]
mod stitch_content;
#[cfg(any(windows, target_os = "macos"))]
mod transform;

// Windows modules refer to each other through crate:: paths.
#[cfg(windows)]
include!("windows_engine.rs");

// Share the capture recipe format, validation and preset list. Platform
// hotkeys and the capture loop are supplied by each desktop backend.
#[cfg(target_os = "macos")]
pub mod quick_action;

#[cfg(target_os = "macos")]
pub mod macos_capture;

#[cfg(target_os = "macos")]
#[allow(dead_code)] // The scrolling editor uses only the geometry and export helpers.
mod long_clip;
#[cfg(target_os = "macos")]
mod long_clip_export;
#[cfg(target_os = "macos")]
mod macos_scroll;

#[cfg(target_os = "macos")]
pub mod macos_editor;

#[cfg(any(target_os = "macos", all(windows, test)))]
mod macos_table;
#[cfg(target_os = "macos")]
pub mod macos_table_preview;
#[cfg(any(target_os = "macos", all(windows, test)))]
pub mod macos_recognition_actions;
#[cfg(target_os = "macos")]
#[path = "recognition_model.rs"]
mod recognition;
#[cfg(target_os = "macos")]
#[allow(dead_code)] // AppKit supplies its own spreadsheet formats.
mod table_export;
#[cfg(target_os = "macos")]
mod table_grid;
#[cfg(target_os = "macos")]
mod table_layout;
#[cfg(target_os = "macos")]
mod table_lines;

#[cfg(target_os = "macos")]
mod save_options;

#[cfg(any(target_os = "macos", all(windows, test)))]
mod macos_local_fill;

// The pixel bridge itself has no AppKit dependency. Exercise its ownership
// and premultiplied-alpha tests on both desktop build hosts.
#[cfg(any(target_os = "macos", all(windows, test)))]
mod macos_selection;

#[cfg(target_os = "macos")]
mod macos_multiscreen;

#[cfg(target_os = "macos")]
pub mod macos_gallery;

#[cfg(target_os = "macos")]
mod video_shortcuts;
#[cfg(any(target_os = "macos", all(windows, test)))]
mod macos_movie_controls;

#[cfg(any(target_os = "macos", all(windows, test)))]
mod macos_subtitles;

#[cfg(any(target_os = "macos", all(windows, test)))]
mod macos_gif_codec;

#[cfg(target_os = "macos")]
pub mod macos_pin;

#[cfg(target_os = "macos")]
pub mod macos_record;
#[cfg(any(windows, target_os = "macos"))]
mod recording_choices;
#[cfg(any(target_os = "macos", all(windows, test)))]
mod macos_record_defaults;

#[cfg(target_os = "macos")]
pub mod macos_image_tools;
#[cfg(target_os = "macos")]
mod image_webp_encode;

#[cfg(target_os = "macos")]
mod image_collage;

#[cfg(target_os = "macos")]
mod image_tool_sharpen;
#[cfg(any(target_os = "macos", all(windows, test)))]
mod macos_sharpen;

#[cfg(target_os = "macos")]
mod image_split;

#[cfg(any(target_os = "macos", all(windows, test)))]
pub mod macos_image_batch;

#[cfg(target_os = "macos")]
pub mod macos_image_inspect;
#[cfg(any(target_os = "macos", all(windows, test)))]
mod macos_inspect_colors;

#[cfg(target_os = "macos")]
#[path = "image_tool_geometry.rs"]
mod image_tool_geometry;
