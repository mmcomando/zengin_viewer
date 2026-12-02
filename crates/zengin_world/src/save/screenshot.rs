//! Save thumbnail capture: resizes the window screenshot into the save directory.

use std::path::PathBuf;

use bevy::prelude::*;
use bevy::render::view::screenshot::ScreenshotCaptured;
use image::ImageFormat;
use image::imageops::FilterType;

/// Size of the saved thumbnail. The load screen slot is 4:3, so a full window
/// screenshot is stretched into this size.
const THUMBNAIL_WIDTH: u32 = 512;
const THUMBNAIL_HEIGHT: u32 = 384;

/// Resizes a captured window screenshot to the load-screen thumbnail size and
/// writes it into the save directory.
pub(crate) fn save_screenshot(path: PathBuf) -> impl FnMut(On<ScreenshotCaptured>) {
    move |captured: On<ScreenshotCaptured>| {
        let _perf = dev_util::perf_debug::PerfDebug::new("save::screenshot::save_screenshot");
        let result = captured
            .image
            .clone()
            .try_into_dynamic()
            .map_err(|error| error.to_string())
            .and_then(|image| {
                image
                    .resize_exact(THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT, FilterType::Triangle)
                    .save_with_format(&path, ImageFormat::Png)
                    .map_err(|error| error.to_string())
            });
        match result {
            Ok(()) => info!("Saved thumbnail to {}", path.display()),
            Err(error) => error!("Failed to save thumbnail {}: {error}", path.display()),
        }
    }
}
