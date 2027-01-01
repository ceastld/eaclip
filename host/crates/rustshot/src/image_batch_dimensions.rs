//! Both batch pickers accept final pixel dimensions, after orientation.
use crate::image_tools::{validate_output, ToolError, ToolLimits, ToolResult};

pub(super) fn parse_dimensions(width: &str, height: &str) -> ToolResult<(u32, u32)> {
    let dimensions = match (width.trim().parse::<u32>(), height.trim().parse::<u32>()) {
        (Ok(width), Ok(height)) if width != 0 && height != 0 => (width, height),
        _ => {
            return Err(ToolError::Invalid(
                tr!(
                    "宽度和高度须为大于 0 的整数",
                    "Width and height must be positive integers"
                )
                .into(),
            ));
        }
    };
    validate_output(dimensions.0, dimensions.1, ToolLimits::default())?;
    Ok(dimensions)
}
