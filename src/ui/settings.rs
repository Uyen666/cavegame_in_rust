//! Live Settings & Pause menu (`GameState::Settings`) controlling render distance,
//! world curvature, smooth lighting, master volume, and world seed.

use bevy::prelude::*;
use bevy::window::{CursorGrabMode, PrimaryWindow};
use noise::{Fbm, Perlin};

use crate::audio::{PlaySfxEvent, SfxKind};
use crate::config::EngineConfig;
use crate::world::{Chunk, TerrainNoise, WorldManager};
use crate::GameState;

/// Tracks which state (`MainMenu` or `InGame`) opened the Settings screen.
#[derive(Resource, Debug, Clone, Copy)]
pub struct SettingsReturnState(pub GameState);

impl Default for SettingsReturnState {
    fn default() -> Self {
        Self(GameState::InGame)
    }
}

#[derive(Component)]
pub struct SettingsRoot;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum SettingsAction {
    RenderDistDec,
    RenderDistInc,
    ToggleCurvature,
    ToggleSmoothLighting,
    VolumeDec,
    VolumeInc,
    RandomizeSeed,
    Back,
    GoMainMenu,
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum SettingsValueLabel {
    RenderDist,
    Curvature,
    SmoothLighting,
    Volume,
    Seed,
}

/// Spawns the live Settings & Pause menu overlay and releases cursor grab.
pub fn setup_settings(
    mut commands: Commands,
    config: Res<EngineConfig>,
    world: Res<WorldManager>,
    return_state: Res<SettingsReturnState>,
    mut q_win: Query<&mut Window, With<PrimaryWindow>>,
) {
    if let Ok(mut win) = q_win.get_single_mut() {
        win.cursor.grab_mode = CursorGrabMode::None;
        win.cursor.visible = true;
    }

    commands
        .spawn((
            NodeBundle {
                style: Style {
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    position_type: PositionType::Absolute,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
                background_color: BackgroundColor(Color::srgba(0.02, 0.04, 0.08, 0.68)),
                z_index: ZIndex::Global(95),
                ..default()
            },
            SettingsRoot,
        ))
        .with_children(|root| {
            root.spawn(NodeBundle {
                style: Style {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    padding: UiRect::axes(Val::Px(36.0), Val::Px(28.0)),
                    row_gap: Val::Px(12.0),
                    border: UiRect::all(Val::Px(2.0)),
                    min_width: Val::Px(480.0),
                    ..default()
                },
                background_color: BackgroundColor(Color::srgba(0.08, 0.10, 0.14, 0.95)),
                border_color: BorderColor(Color::srgb(0.45, 0.62, 0.80)),
                ..default()
            })
            .with_children(|panel| {
                panel.spawn(TextBundle::from_section(
                    "SETTINGS & PAUSE",
                    TextStyle {
                        font_size: 26.0,
                        color: Color::srgb(0.92, 0.96, 1.0),
                        ..default()
                    },
                ));

                // 1. Render Distance row
                spawn_stepper_row(
                    panel,
                    "Render Distance",
                    format!("{} Chunks ({}m)", config.render_distance, config.render_distance * 32),
                    SettingsValueLabel::RenderDist,
                    SettingsAction::RenderDistDec,
                    SettingsAction::RenderDistInc,
                );

                // 2. Master Volume row
                spawn_stepper_row(
                    panel,
                    "Master Volume",
                    format!("{:.0}%", config.master_volume * 100.0),
                    SettingsValueLabel::Volume,
                    SettingsAction::VolumeDec,
                    SettingsAction::VolumeInc,
                );

                // 3. World Curvature toggle row
                spawn_toggle_row(
                    panel,
                    "World Curvature",
                    format_curvature(config.world_curvature_radius),
                    SettingsValueLabel::Curvature,
                    SettingsAction::ToggleCurvature,
                );

                // 4. Smooth Lighting toggle row
                spawn_toggle_row(
                    panel,
                    "Smooth Lighting (AO)",
                    if config.smooth_lighting { "ON".into() } else { "OFF".into() },
                    SettingsValueLabel::SmoothLighting,
                    SettingsAction::ToggleSmoothLighting,
                );

                // 5. World Seed row
                spawn_toggle_row(
                    panel,
                    "World Seed (New World)",
                    format!("Seed: {}", world.seed),
                    SettingsValueLabel::Seed,
                    SettingsAction::RandomizeSeed,
                );

                // Footer action buttons
                panel
                    .spawn(NodeBundle {
                        style: Style {
                            flex_direction: FlexDirection::Row,
                            column_gap: Val::Px(12.0),
                            margin: UiRect::top(Val::Px(10.0)),
                            ..default()
                        },
                        ..default()
                    })
                    .with_children(|row| {
                        let back_label = if return_state.0 == GameState::InGame {
                            "RESUME GAME [ESC]"
                        } else {
                            "BACK [ESC]"
                        };
                        spawn_action_btn(row, back_label, SettingsAction::Back, 190.0);

                        if return_state.0 == GameState::InGame {
                            spawn_action_btn(row, "MAIN MENU", SettingsAction::GoMainMenu, 150.0);
                        }
                    });
            });
        });
}

fn format_curvature(radius: f32) -> String {
    if radius > 1.0 {
        format!("ON ({:.0} km)", radius / 1000.0)
    } else {
        "OFF (Flat)".to_string()
    }
}

fn spawn_stepper_row(
    parent: &mut ChildBuilder,
    title: &str,
    initial_val: String,
    label_kind: SettingsValueLabel,
    dec_action: SettingsAction,
    inc_action: SettingsAction,
) {
    parent
        .spawn(NodeBundle {
            style: Style {
                width: Val::Percent(100.0),
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                column_gap: Val::Px(12.0),
                ..default()
            },
            ..default()
        })
        .with_children(|row| {
            row.spawn(TextBundle::from_section(
                title,
                TextStyle {
                    font_size: 15.0,
                    color: Color::srgb(0.84, 0.88, 0.94),
                    ..default()
                },
            ));

            row.spawn(NodeBundle {
                style: Style {
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(8.0),
                    ..default()
                },
                ..default()
            })
            .with_children(|ctrl| {
                spawn_action_btn(ctrl, "-", dec_action, 36.0);
                ctrl.spawn((
                    TextBundle::from_section(
                        initial_val,
                        TextStyle {
                            font_size: 14.0,
                            color: Color::WHITE,
                            ..default()
                        },
                    )
                    .with_style(Style {
                        min_width: Val::Px(135.0),
                        ..default()
                    }),
                    label_kind,
                ));
                spawn_action_btn(ctrl, "+", inc_action, 36.0);
            });
        });
}

fn spawn_toggle_row(
    parent: &mut ChildBuilder,
    title: &str,
    initial_val: String,
    label_kind: SettingsValueLabel,
    action: SettingsAction,
) {
    parent
        .spawn(NodeBundle {
            style: Style {
                width: Val::Percent(100.0),
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                column_gap: Val::Px(12.0),
                ..default()
            },
            ..default()
        })
        .with_children(|row| {
            row.spawn(TextBundle::from_section(
                title,
                TextStyle {
                    font_size: 15.0,
                    color: Color::srgb(0.84, 0.88, 0.94),
                    ..default()
                },
            ));

            row.spawn((
                ButtonBundle {
                    style: Style {
                        width: Val::Px(220.0),
                        height: Val::Px(34.0),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        border: UiRect::all(Val::Px(2.0)),
                        ..default()
                    },
                    background_color: BackgroundColor(Color::srgb(0.16, 0.22, 0.30)),
                    border_color: BorderColor(Color::srgb(0.42, 0.56, 0.72)),
                    ..default()
                },
                action,
            ))
            .with_children(|btn| {
                btn.spawn((
                    TextBundle::from_section(
                        initial_val,
                        TextStyle {
                            font_size: 14.0,
                            color: Color::WHITE,
                            ..default()
                        },
                    ),
                    label_kind,
                ));
            });
        });
}

fn spawn_action_btn(parent: &mut ChildBuilder, text: &str, action: SettingsAction, width: f32) {
    parent
        .spawn((
            ButtonBundle {
                style: Style {
                    width: Val::Px(width),
                    height: Val::Px(34.0),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border: UiRect::all(Val::Px(2.0)),
                    ..default()
                },
                background_color: BackgroundColor(Color::srgb(0.16, 0.22, 0.30)),
                border_color: BorderColor(Color::srgb(0.42, 0.56, 0.72)),
                ..default()
            },
            action,
        ))
        .with_children(|btn| {
            btn.spawn(TextBundle::from_section(
                text,
                TextStyle {
                    font_size: 14.0,
                    color: Color::WHITE,
                    ..default()
                },
            ));
        });
}

/// Handles Settings button interactions, ESC navigation, and live engine config updates.
pub fn update_settings(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    mut q_buttons: Query<(&Interaction, &SettingsAction, &mut BackgroundColor, &mut BorderColor), Changed<Interaction>>,
    mut q_labels: Query<(&SettingsValueLabel, &mut Text)>,
    mut config: ResMut<EngineConfig>,
    mut world: ResMut<WorldManager>,
    mut lod_mgr: Option<ResMut<crate::render::lod::LODManager>>,
    mut q_chunks: Query<&mut Chunk>,
    mut q_player: Query<&mut crate::player::Player>,
    return_state: Res<SettingsReturnState>,
    mut next_state: ResMut<NextState<GameState>>,
    mut sfx: EventWriter<PlaySfxEvent>,
) {
    if keys.just_pressed(KeyCode::Escape) || keys.just_pressed(KeyCode::Tab) {
        sfx.send(PlaySfxEvent::new(SfxKind::UiClick));
        next_state.set(return_state.0);
        return;
    }

    let mut changed = false;
    for (interaction, &action, mut bg, mut border) in q_buttons.iter_mut() {
        match *interaction {
            Interaction::Pressed => {
                match action {
                    SettingsAction::RenderDistDec => {
                        config.render_distance = config.render_distance.saturating_sub(1).max(6);
                        changed = true;
                    }
                    SettingsAction::RenderDistInc => {
                        config.render_distance = (config.render_distance + 1).min(16);
                        changed = true;
                    }
                    SettingsAction::VolumeDec => {
                        config.master_volume = ((config.master_volume - 0.1) * 10.0).round().max(0.0) / 10.0;
                        changed = true;
                    }
                    SettingsAction::VolumeInc => {
                        config.master_volume = ((config.master_volume + 0.1) * 10.0).round().min(10.0) / 10.0;
                        changed = true;
                    }
                    SettingsAction::ToggleCurvature => {
                        config.world_curvature_radius = if config.world_curvature_radius > 1.0 { 0.0 } else { 24000.0 };
                        changed = true;
                    }
                    SettingsAction::ToggleSmoothLighting => {
                        config.smooth_lighting = !config.smooth_lighting;
                        for mut chunk in q_chunks.iter_mut() {
                            chunk.is_dirty = true;
                        }
                        changed = true;
                    }
                    SettingsAction::RandomizeSeed => {
                        let new_seed = world.seed.wrapping_mul(1664525).wrapping_add(1013904223) % 999_999 + 1;
                        world.seed = new_seed;
                        world.climate_noise = std::sync::Arc::new(TerrainNoise(Fbm::<Perlin>::new(new_seed)));
                        // Clear loaded chunks and LOD regions so the new seed streams cleanly
                        for (_, entry) in world.chunks.drain() {
                            if let Some(ent) = entry.entity {
                                commands.entity(ent).despawn_recursive();
                            }
                        }
                        world.loading_chunks.clear();
                        world.vacuum_chunks.clear();
                        world.heightmap_cache.clear();
                        world.dirty_chunks_for_meshing.clear();
                        world.fluid_queue.clear();
                        if let Some(ref mut lod) = lod_mgr {
                            for (_, ent) in lod.loaded_regions.drain() {
                                commands.entity(ent).despawn_recursive();
                            }
                            lod.loading_regions.clear();
                            lod.initialized = false;
                        }
                        if let Ok(mut player) = q_player.get_single_mut() {
                            player.has_spawned = false;
                        }
                        println!("[Settings] Switched world seed to {} and queued terrain reload.", new_seed);
                        changed = true;
                    }
                    SettingsAction::Back => {
                        next_state.set(return_state.0);
                    }
                    SettingsAction::GoMainMenu => {
                        next_state.set(GameState::MainMenu);
                    }
                }
                sfx.send(PlaySfxEvent::new(SfxKind::UiClick));
            }
            Interaction::Hovered => {
                *bg = BackgroundColor(Color::srgb(0.24, 0.34, 0.46));
                *border = BorderColor(Color::srgb(0.75, 0.88, 1.0));
            }
            Interaction::None => {
                *bg = BackgroundColor(Color::srgb(0.16, 0.22, 0.30));
                *border = BorderColor(Color::srgb(0.42, 0.56, 0.72));
            }
        }
    }

    if changed {
        for (kind, mut text) in q_labels.iter_mut() {
            text.sections[0].value = match kind {
                SettingsValueLabel::RenderDist => {
                    format!("{} Chunks ({}m)", config.render_distance, config.render_distance * 32)
                }
                SettingsValueLabel::Curvature => format_curvature(config.world_curvature_radius),
                SettingsValueLabel::SmoothLighting => {
                    if config.smooth_lighting { "ON".into() } else { "OFF".into() }
                }
                SettingsValueLabel::Volume => format!("{:.0}%", config.master_volume * 100.0),
                SettingsValueLabel::Seed => format!("Seed: {}", world.seed),
            };
        }
    }
}

/// Allows opening Settings/Pause from `InGame` using `[TAB]` when no modal crafting/inventory UI is open.
pub fn toggle_ingame_settings_hotkey(
    keys: Res<ButtonInput<KeyCode>>,
    inv_state: Option<Res<crate::ui::inventory::InventoryScreenState>>,
    knapping_state: Option<Res<crate::ui::knapping::KnappingState>>,
    clay_state: Option<Res<crate::ui::clay_forming::ClayFormingState>>,
    mut return_state: ResMut<SettingsReturnState>,
    mut next_state: ResMut<NextState<GameState>>,
    mut sfx: EventWriter<PlaySfxEvent>,
) {
    let any_modal_open = inv_state.as_ref().map_or(false, |s| s.is_open)
        || knapping_state.as_ref().map_or(false, |s| s.is_open)
        || clay_state.as_ref().map_or(false, |s| s.is_open);

    if !any_modal_open && keys.just_pressed(KeyCode::Tab) {
        sfx.send(PlaySfxEvent::new(SfxKind::UiClick));
        return_state.0 = GameState::InGame;
        next_state.set(GameState::Settings);
    }
}

/// Despawns the Settings overlay when leaving `GameState::Settings`.
pub fn cleanup_settings(mut commands: Commands, q_root: Query<Entity, With<SettingsRoot>>) {
    for ent in q_root.iter() {
        commands.entity(ent).despawn_recursive();
    }
}
