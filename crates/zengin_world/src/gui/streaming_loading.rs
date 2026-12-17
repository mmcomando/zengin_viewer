//! Minimal in-game indicator showing how many important streamed objects are
//! still waiting for their models.

use bevy::prelude::*;

use crate::AppState;
use dev_util::ImportantLoadedManager;
use dev_util::perf_debug;
use dev_util::ui_kit::{UiText, set_display, set_text};

pub struct StreamingLoadingPlugin;

impl Plugin for StreamingLoadingPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(AppState::InGame), spawn_streaming_loading);
        app.add_systems(
            Update,
            update_streaming_loading.run_if(in_state(AppState::InGame)),
        );
    }
}

const BAR_WIDTH: f32 = 220.0;
const BAR_HEIGHT: f32 = 26.0;
const BAR_TOP: f32 = 50.0;
const BAR_BACKGROUND: Color = Color::srgba(0.05, 0.05, 0.05, 0.8);
const BAR_BORDER: Color = Color::srgba(0.22, 0.2, 0.16, 0.9);
const TEXT_FONT_SIZE: f32 = 14.0;
const BAR_Z_INDEX: i32 = 20;

#[derive(Component)]
struct StreamingLoadingRootMarker;

#[derive(Component)]
struct StreamingLoadingTextMarker;

fn spawn_streaming_loading(mut commands: Commands) {
    let _perf = perf_debug!();
    commands
        .spawn((
            StreamingLoadingRootMarker,
            DespawnOnExit(AppState::InGame),
            GlobalZIndex(BAR_Z_INDEX),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(50.0),
                top: Val::Px(BAR_TOP),
                margin: UiRect {
                    left: Val::Px(-BAR_WIDTH / 2.0),
                    ..default()
                },
                width: Val::Px(BAR_WIDTH),
                height: Val::Px(BAR_HEIGHT),
                border: UiRect::all(Val::Px(1.0)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                display: Display::None,
                ..default()
            },
            BackgroundColor(BAR_BACKGROUND),
            BorderColor::all(BAR_BORDER),
        ))
        .with_child((
            StreamingLoadingTextMarker,
            UiText::new("", TEXT_FONT_SIZE, Color::WHITE).justify(Justify::Center),
        ));
}

fn update_streaming_loading(
    manager: Res<ImportantLoadedManager>,
    root: Single<&mut Node, With<StreamingLoadingRootMarker>>,
    text: Single<&mut Text, With<StreamingLoadingTextMarker>>,
) {
    let _perf = perf_debug!();
    let important = manager.important_pending();
    let mut root = root.into_inner();
    set_display(&mut root, important > 0);
    if important == 0 {
        return;
    }
    let label = format!("Loading objects: {important}");
    let mut text = text.into_inner();
    set_text(&mut text, &label);
}
