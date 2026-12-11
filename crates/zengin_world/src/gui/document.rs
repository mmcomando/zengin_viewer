//! Document and map viewer requested by `Doc_Show`.
//!
//! Pages are drawn side by side at a fixed layout size on a transparent
//! full-screen root, so the world stays visible around them. The viewer blocks
//! gameplay input and closes on `Back`, `CancelAction` or the inventory key.
//! Text pages and the player cursor are not rendered yet.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use leafwing_input_manager::prelude::ActionState;

use crate::gui::InventoryUiState;
use crate::messages::ShowDocument;
use crate::{ZenginVfs, resolve_texture_asset};
use dev_util::perf_debug;
use dev_util::ui_kit::{set_visibility, spawn_gui_root};
use input_core::{GuiAction, GuiInputMarker};

/// Layout size of one document page in interface units.
const PAGE_SIZE: Vec2 = Vec2::new(800.0, 600.0);
/// Above the HUD and menu screens, below the chapter splash and loading screen.
const DOCUMENT_Z_INDEX: i32 = 50;

pub struct DocumentUiPlugin;

impl Plugin for DocumentUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DocumentUiState>();
        app.add_systems(Startup, spawn_document_root);
        app.add_systems(
            Update,
            (
                show_document,
                close_document_on_cancel,
                sync_document_visibility.run_if(resource_changed::<DocumentUiState>),
            )
                .run_if(in_state(crate::AppState::InGame)),
        );
    }
}

/// Whether the document viewer is open.
#[derive(Resource, Default)]
pub struct DocumentUiState {
    open: bool,
}

impl DocumentUiState {
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Hides the viewer; the visibility sync system applies it.
    pub fn close(&mut self) {
        self.open = false;
    }
}

#[derive(Component)]
struct DocumentRootMarker;

fn spawn_document_root(mut commands: Commands) {
    let _perf = perf_debug!();
    let root = spawn_gui_root(&mut commands, DocumentRootMarker);
    commands.entity(root).insert((
        GlobalZIndex(DOCUMENT_Z_INDEX),
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            flex_direction: FlexDirection::Row,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
    ));
}

fn show_document(
    mut commands: Commands,
    mut documents: MessageReader<ShowDocument>,
    vfs: Res<ZenginVfs>,
    asset_server: Res<AssetServer>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut state: ResMut<DocumentUiState>,
    mut inventory: ResMut<InventoryUiState>,
    root: Single<(Entity, &mut Visibility), With<DocumentRootMarker>>,
) {
    let _perf = perf_debug!();
    // Only the newest request of the frame matters.
    let Some(document) = documents.read().last() else {
        return;
    };

    let mut textures = Vec::new();
    for image in document_images(&document.0) {
        let Some(path) = resolve_texture_asset(&vfs, image) else {
            warn!("Document page texture({image}) not found");
            continue;
        };
        textures.push(path);
    }
    if textures.is_empty() {
        warn!("Document has no usable page image");
        return;
    }

    let (root_entity, mut visibility) = root.into_inner();
    set_visibility(&mut visibility, true);
    commands.entity(root_entity).despawn_children();

    let scale = windows.iter().next().map_or(1.0, Window::scale_factor);
    for texture in textures {
        let mut image = ImageNode::new(asset_server.load(texture));
        image.image_mode = NodeImageMode::Stretch;
        commands.spawn((
            ChildOf(root_entity),
            image,
            Node {
                width: Val::Px(PAGE_SIZE.x * scale),
                height: Val::Px(PAGE_SIZE.y * scale),
                ..default()
            },
        ));
    }
    state.open = true;
    if inventory.is_open() {
        inventory.close();
    }
}

/// Page images in document order, falling back to the document default image.
fn document_images(document: &zengin_protocol::DocumentModel) -> Vec<&str> {
    if document.pages.is_empty() {
        return vec![document.default_image.as_str()];
    }
    document
        .pages
        .iter()
        .map(|page| {
            if page.image.is_empty() {
                document.default_image.as_str()
            } else {
                page.image.as_str()
            }
        })
        .collect()
}

fn close_document_on_cancel(
    action_state: Single<&ActionState<GuiAction>, With<GuiInputMarker>>,
    mut state: ResMut<DocumentUiState>,
) {
    let _perf = perf_debug!();
    if state.is_open() && action_state.just_pressed(&GuiAction::CancelAction) {
        state.close();
    }
}

fn sync_document_visibility(
    state: Res<DocumentUiState>,
    root: Single<&mut Visibility, With<DocumentRootMarker>>,
) {
    let _perf = perf_debug!();
    let mut visibility = root.into_inner();
    set_visibility(&mut visibility, state.open);
}

/// Closes the viewer and drops its pages. The root is application-lifetime and
/// its visibility only follows `DocumentUiState`, so a world/scenario reset has
/// to hide it explicitly instead of waiting for the change-driven sync.
pub(crate) fn clear_document(world: &mut World) {
    if let Some(mut state) = world.get_resource_mut::<DocumentUiState>() {
        state.open = false;
    }
    let roots: Vec<Entity> = world
        .query_filtered::<Entity, With<DocumentRootMarker>>()
        .iter(world)
        .collect();
    for root in roots {
        if let Some(mut visibility) = world.get_mut::<Visibility>(root) {
            set_visibility(&mut visibility, false);
        }
        let children: Vec<Entity> = world
            .get::<Children>(root)
            .map(|children| children.iter().collect())
            .unwrap_or_default();
        for child in children {
            if world.get_entity(child).is_ok() {
                world.despawn(child);
            }
        }
    }
}
