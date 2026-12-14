//! Document and map viewer requested by `Doc_Show`.
//!
//! Pages are drawn side by side at a fixed layout size on a transparent
//! full-screen root, so the world stays visible around them. The viewer blocks
//! gameplay input and closes on `Back`, `CancelAction` or the inventory key.
//! Page text is drawn with the default UI font; the player cursor is not
//! rendered yet.

use bevy::prelude::*;
use bevy::ui::UiSystems;
use bevy::window::PrimaryWindow;
use leafwing_input_manager::prelude::ActionState;
use zengin_protocol::DocumentMargins;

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
        app.add_systems(
            PostUpdate,
            layout_page_text
                .after(UiSystems::Layout)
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

/// Page text waiting for its background texture to load before it can be laid
/// out against the texture's pixel size.
#[derive(Component)]
struct PageTextMarker {
    lines: Vec<String>,
    margins: DocumentMargins,
}

/// Resolved data needed to draw one page.
struct PageRender<'a> {
    image: &'a str,
    lines: &'a [String],
    margins: DocumentMargins,
}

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

    let mut pages = Vec::new();
    for page in render_pages(&document.0) {
        let Some(path) = resolve_texture_asset(&vfs, page.image) else {
            warn!("Document page texture({}) not found", page.image);
            continue;
        };
        pages.push((path, page.lines.to_vec(), page.margins));
    }
    if pages.is_empty() {
        warn!("Document has no usable page image");
        return;
    }

    let (root_entity, mut visibility) = root.into_inner();
    set_visibility(&mut visibility, true);
    commands.entity(root_entity).despawn_children();

    let size_px = PAGE_SIZE * windows.iter().next().map_or(1.0, Window::scale_factor);
    for (path, lines, margins) in pages {
        let mut image = ImageNode::new(asset_server.load(path));
        image.image_mode = NodeImageMode::Stretch;
        let page_entity = commands
            .spawn((
                ChildOf(root_entity),
                image,
                Node {
                    width: Val::Px(size_px.x),
                    height: Val::Px(size_px.y),
                    overflow: Overflow::clip(),
                    ..default()
                },
            ))
            .id();
        if !lines.is_empty() {
            commands
                .entity(page_entity)
                .insert(PageTextMarker { lines, margins });
        }
    }
    state.open = true;
    if inventory.is_open() {
        inventory.close();
    }
}

/// Draws each page's text once its background texture is loaded. Margins are in
/// texture pixels, so they are scaled to the displayed page size.
fn layout_page_text(
    mut commands: Commands,
    pages: Query<(Entity, &PageTextMarker, &ImageNode, &ComputedNode)>,
    images: Res<Assets<Image>>,
) {
    for (entity, page, image_node, node) in &pages {
        let Some(image) = images.get(&image_node.image) else {
            continue;
        };
        let texture_size = image.size_f32();
        if texture_size.x <= 0.0 || texture_size.y <= 0.0 {
            continue;
        }
        let page_size = node.size();
        let scale = page_size / texture_size;
        let left = page.margins.left.max(0) as f32 * scale.x;
        let top = page.margins.top.max(0) as f32 * scale.y;
        let right = page.margins.right.max(0) as f32 * scale.x;
        let width = (page_size.x - left - right).max(0.0);
        let font_size = (page_size.y / 40.0).clamp(8.0, 32.0);
        commands.spawn((
            ChildOf(entity),
            Text::new(page.lines.join("\n")),
            TextFont {
                font_size: font_size.into(),
                ..default()
            },
            TextColor(Color::srgb(0.04, 0.04, 0.04)),
            TextLayout::justify(Justify::Left),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(left),
                top: Val::Px(top),
                width: Val::Px(width),
                ..default()
            },
        ));
        commands.entity(entity).remove::<PageTextMarker>();
    }
}

/// Pages in document order, each resolving its background and margins against
/// the document defaults.
fn render_pages(document: &zengin_protocol::DocumentModel) -> Vec<PageRender<'_>> {
    if document.pages.is_empty() {
        return vec![PageRender {
            image: &document.default_image,
            lines: &[],
            margins: document.margins,
        }];
    }
    document
        .pages
        .iter()
        .map(|page| PageRender {
            image: if page.image.is_empty() {
                &document.default_image
            } else {
                &page.image
            },
            lines: &page.lines,
            margins: page.margins.unwrap_or(document.margins),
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
            .map_or_else(Vec::new, |children| children.iter().collect());
        for child in children {
            if world.get_entity(child).is_ok() {
                world.despawn(child);
            }
        }
    }
}
