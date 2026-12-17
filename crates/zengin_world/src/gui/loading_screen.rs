//! Full-screen loading artwork and progress bar driven by important object
//! loads.

use std::sync::PoisonError;

use bevy::asset::LoadState;
use bevy::prelude::*;

use crate::{AppState, LoadingScreenReady, LoadingScreenState};
use crate::{LoadingWorld, ZenginVfs, get_full_texture_path, get_zengin_asset_bytes};
use dev_util::ui_kit::{set_visibility, spawn_gui_root};
use dev_util::{ImportantLoadedManager, perf_debug, track_important_loading};

/// Loading banner used by worlds without dedicated artwork.
const FALLBACK_BANNER: &str = "LOADING.TGA";

/// Bar rectangle in percent of the window, taken from the original 640x480
/// loading screen.
const BAR_RIGHT: Val = Val::Percent(9.8);
const BAR_TOP: Val = Val::Percent(13.6);
const BAR_WIDTH: Val = Val::Percent(28.0);
const BAR_HEIGHT: Val = Val::Percent(2.7);

/// Frame area inside `PROGRESS.TGA`; the texture is mostly empty margin.
const BAR_FRAME_MIN: Vec2 = Vec2::new(71.0, 20.0);
const BAR_FRAME_MAX: Vec2 = Vec2::new(445.0, 51.0);

/// Fill insets as a percentage of the frame, matching the frame's inner edge.
const FILL_LEFT: f32 = 1.0;
const FILL_TOP: f32 = 17.0;
const FILL_HEIGHT: f32 = 66.0;
/// Fill width at full progress.
const FILL_MAX_WIDTH: f32 = 98.0;

/// Fallback wait before the world starts even if the loading screen artwork
/// never finishes loading.
const GATE_TIMEOUT: f32 = 5.0;

/// Frames important loads must stay pending in `InGame` before the screen shows.
const IN_GAME_AUTO_SHOW_DELAY_FRAMES: u32 = 10;

pub struct LoadingScreenPlugin;

impl Plugin for LoadingScreenPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LoadingScreenState>();
        app.init_resource::<LoadingScreenGate>();
        app.add_systems(
            Update,
            (
                auto_show_loading_screen,
                open_loading_screen_if_requested,
                advance_loading_screen_gate,
                update_loading_screen,
            )
                .chain()
                .after(track_important_loading),
        );
    }
}

#[derive(Component)]
struct LoadingScreenRootMarker;

#[derive(Component)]
struct LoadingBannerMarker;

#[derive(Component)]
struct LoadingBarFrameMarker;

#[derive(Component)]
struct LoadingBarFillMarker;

/// Whether the loading screen artwork was already visible for one rendered
/// frame. The world preparation waits one more frame so the first heavy loading
/// frame is drawn behind the loading screen.
#[derive(Resource, Default)]
struct LoadingScreenGate {
    assets_shown: bool,
    waited: f32,
}

fn auto_show_loading_screen(
    app_state: Res<State<AppState>>,
    important: Res<ImportantLoadedManager>,
    mut loading: ResMut<LoadingScreenState>,
    mut delayed_frames: Local<u32>,
) {
    if !matches!(app_state.get(), AppState::LoadScreen | AppState::InGame) {
        *delayed_frames = 0;
        return;
    }
    if important.important_pending() == 0 || loading.is_active() {
        *delayed_frames = 0;
        return;
    }
    if matches!(app_state.get(), AppState::InGame)
        && !auto_show_delay_elapsed(&mut delayed_frames, IN_GAME_AUTO_SHOW_DELAY_FRAMES)
    {
        return;
    }
    loading.auto_start();
    *delayed_frames = 0;
}

fn auto_show_delay_elapsed(frames: &mut u32, delay_frames: u32) -> bool {
    if *frames >= delay_frames {
        return true;
    }
    *frames += 1;
    false
}

#[allow(clippy::too_many_arguments)]
fn open_loading_screen_if_requested(
    mut commands: Commands,
    loading: Res<LoadingScreenState>,
    mut last_serial: Local<u64>,
    asset_server: Res<AssetServer>,
    vfs: Res<ZenginVfs>,
    world: Res<LoadingWorld>,
    mut gate: ResMut<LoadingScreenGate>,
    mut ready: ResMut<LoadingScreenReady>,
    roots: Query<Entity, With<LoadingScreenRootMarker>>,
    mut banners: Query<&mut ImageNode, With<LoadingBannerMarker>>,
    mut fills: Query<&mut Node, With<LoadingBarFillMarker>>,
) {
    let _perf = perf_debug!();
    let serial = loading.open_serial();
    if serial == *last_serial {
        return;
    }
    *last_serial = serial;
    gate.assets_shown = false;
    gate.waited = 0.0;
    if loading.is_waiting_for_world() {
        ready.0 = false;
    }
    let banner = asset_server.load(loading_banner_path(&vfs, &world.0));

    let Some(root) = roots.iter().next() else {
        spawn_loading_screen(&mut commands, &asset_server, banner);
        return;
    };
    commands.entity(root).insert(Visibility::Visible);
    for mut banner_node in &mut banners {
        banner_node.image = banner.clone();
    }
    for mut fill in &mut fills {
        fill.width = Val::Percent(0.0);
    }
}

fn advance_loading_screen_gate(
    time: Res<Time>,
    asset_server: Res<AssetServer>,
    mut gate: ResMut<LoadingScreenGate>,
    mut ready: ResMut<LoadingScreenReady>,
    banners: Query<&ImageNode, With<LoadingBannerMarker>>,
    frames: Query<&ImageNode, With<LoadingBarFrameMarker>>,
    fills: Query<&ImageNode, With<LoadingBarFillMarker>>,
) {
    let _perf = perf_debug!();
    if ready.0 {
        return;
    }
    if gate.assets_shown {
        ready.0 = true;
        return;
    }
    gate.waited += time.delta_secs();
    if gate.waited >= GATE_TIMEOUT {
        warn!("Loading screen still not ready after {GATE_TIMEOUT}s, starting world load");
        ready.0 = true;
        return;
    }

    let nodes = banners.iter().chain(frames.iter()).chain(fills.iter());
    let mut count = 0usize;
    for node in nodes {
        count += 1;
        match asset_server.get_load_state(node.image.id()) {
            Some(LoadState::Loaded) => {}
            Some(LoadState::Failed(error)) => {
                warn!("Loading screen asset failed, spawning world without it: {error}");
            }
            _ => return,
        }
    }
    if count > 0 {
        gate.assets_shown = true;
    }
}

fn update_loading_screen(
    app_state: Res<State<AppState>>,
    important: Res<ImportantLoadedManager>,
    mut loading: ResMut<LoadingScreenState>,
    mut ready: ResMut<LoadingScreenReady>,
    mut roots: Query<&mut Visibility, With<LoadingScreenRootMarker>>,
    mut fills: Query<&mut Node, With<LoadingBarFillMarker>>,
) {
    let _perf = perf_debug!();
    if matches!(app_state.get(), AppState::MainMenu) && !loading.is_waiting_for_world() {
        loading.finish();
    }
    let pending = important.important_pending();
    let active = loading.advance(pending, ready.0);
    for mut visibility in &mut roots {
        set_visibility(&mut visibility, active);
    }
    if !active {
        ready.0 = true;
        set_fill_width(&mut fills, 0.0);
        return;
    }
    set_fill_width(&mut fills, FILL_MAX_WIDTH * loading.progress(pending));
}

fn set_fill_width(fills: &mut Query<&mut Node, With<LoadingBarFillMarker>>, percent: f32) {
    let width = Val::Percent(percent);
    for mut fill in fills {
        if fill.width != width {
            fill.width = width;
        }
    }
}

fn spawn_loading_screen(
    commands: &mut Commands,
    asset_server: &AssetServer,
    banner: Handle<Image>,
) {
    let root = spawn_gui_root(commands, LoadingScreenRootMarker);
    commands.entity(root).insert((
        Visibility::Visible,
        GlobalZIndex(150),
        BackgroundColor(Color::BLACK),
    ));

    let mut banner_node = ImageNode::new(banner);
    banner_node.image_mode = NodeImageMode::Stretch;
    commands.spawn((
        ChildOf(root),
        LoadingBannerMarker,
        banner_node,
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        },
    ));

    spawn_progress_bar(commands, asset_server, root);
}

fn spawn_progress_bar(commands: &mut Commands, asset_server: &AssetServer, parent: Entity) {
    let mut frame = ImageNode::new(asset_server.load(get_full_texture_path("PROGRESS.TGA")));
    frame.image_mode = NodeImageMode::Stretch;
    frame.rect = Some(Rect::new(
        BAR_FRAME_MIN.x,
        BAR_FRAME_MIN.y,
        BAR_FRAME_MAX.x,
        BAR_FRAME_MAX.y,
    ));
    let bar = commands
        .spawn((
            ChildOf(parent),
            LoadingBarFrameMarker,
            frame,
            Node {
                position_type: PositionType::Absolute,
                right: BAR_RIGHT,
                top: BAR_TOP,
                width: BAR_WIDTH,
                height: BAR_HEIGHT,
                ..default()
            },
        ))
        .id();

    let mut fill = ImageNode::new(asset_server.load(get_full_texture_path("PROGRESS_BAR.TGA")));
    fill.image_mode = NodeImageMode::Stretch;
    commands.spawn((
        ChildOf(bar),
        LoadingBarFillMarker,
        fill,
        Node {
            position_type: PositionType::Absolute,
            left: Val::Percent(FILL_LEFT),
            top: Val::Percent(FILL_TOP),
            width: Val::Percent(0.0),
            height: Val::Percent(FILL_HEIGHT),
            ..default()
        },
    ));
}

/// `LOADING_<WORLD>.TGA` for the world basename, or [`FALLBACK_BANNER`] when the
/// world has no dedicated artwork.
fn loading_banner_path(vfs: &ZenginVfs, world_name: &str) -> String {
    let world = world_name.rsplit('/').next().unwrap_or(world_name);
    let candidate = get_full_texture_path(&format!("LOADING_{}.TGA", world.to_uppercase()));
    if asset_exists(vfs, &candidate) {
        return candidate;
    }
    get_full_texture_path(FALLBACK_BANNER)
}

fn asset_exists(vfs: &ZenginVfs, path: &str) -> bool {
    let relative = path.strip_prefix("zengin://").unwrap_or(path);
    let vfs = vfs.0.lock().unwrap_or_else(PoisonError::into_inner);
    get_zengin_asset_bytes(&vfs, relative).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_game_auto_show_waits_for_delay_frames() {
        let mut frames = 0;
        for _ in 0..IN_GAME_AUTO_SHOW_DELAY_FRAMES {
            assert!(!auto_show_delay_elapsed(
                &mut frames,
                IN_GAME_AUTO_SHOW_DELAY_FRAMES
            ));
        }
        assert!(auto_show_delay_elapsed(
            &mut frames,
            IN_GAME_AUTO_SHOW_DELAY_FRAMES
        ));
    }
}
