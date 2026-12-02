//! Save thumbnail overlay of the load screen.

use std::path::{Path, PathBuf};

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;

use crate::MenuDefinition;
use crate::gui::menu_screen::{item_rect, menu_area};
use crate::save::SaveEntry;

/// Overlay image showing the highlighted save's screenshot.
#[derive(Component)]
pub(crate) struct SaveThumbnailMarker;

/// Last loaded save thumbnail, so the image is decoded only when the selection
/// changes.
#[derive(Resource, Default)]
pub(crate) struct SaveThumbnailCache {
    path: Option<PathBuf>,
    pub(crate) handle: Option<Handle<Image>>,
}

const THUMBNAIL_ITEM: &str = "MENUITEM_LOADSAVE_THUMBPIC";

pub(super) fn update_thumbnail(
    images: &mut Assets<Image>,
    cache: &mut SaveThumbnailCache,
    entry: Option<&SaveEntry>,
) {
    let path = entry.and_then(|entry| {
        entry
            .metadata
            .screenshot
            .as_ref()
            .map(|name| entry.path.join(name))
    });
    if cache.path == path {
        return;
    }
    cache.path.clone_from(&path);
    cache.handle = path
        .as_deref()
        .and_then(|path| load_thumbnail_image(images, path));
}

fn load_thumbnail_image(images: &mut Assets<Image>, path: &Path) -> Option<Handle<Image>> {
    let image = image::open(path).ok()?;
    Some(images.add(Image::from_dynamic(
        image,
        true,
        RenderAssetUsages::default(),
    )))
}

pub(super) fn spawn_thumbnail_overlay(
    commands: &mut Commands,
    definition: &MenuDefinition,
    area: Entity,
    window_size: Vec2,
    scale: f32,
    handle: Option<Handle<Image>>,
) {
    let Some(item) = definition
        .items
        .iter()
        .find(|item| item.name == THUMBNAIL_ITEM)
    else {
        return;
    };
    let area_rect = menu_area(definition, window_size, scale);
    let (x, y, width, height) = item_rect(item, Vec2::new(area_rect.width, area_rect.height));
    let has_image = handle.is_some();
    let mut image = handle.map_or_else(ImageNode::default, ImageNode::new);
    image.image_mode = NodeImageMode::Stretch;
    if !has_image {
        image.color = Color::NONE;
    }
    commands.spawn((
        ChildOf(area),
        SaveThumbnailMarker,
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(x),
            top: Val::Px(y),
            width: Val::Px(width),
            height: Val::Px(height),
            ..default()
        },
        image,
    ));
}
