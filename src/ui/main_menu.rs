//! Main Menu overlay rendered over the live 3D voxel horizon (`GameState::MainMenu`).

use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, PrimaryWindow};

use crate::audio::{PlaySfxEvent, SfxKind};
use crate::ui::settings::SettingsReturnState;
use crate::GameState;

#[derive(Component)]
pub struct MainMenuRoot;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum MainMenuAction {
    Play,
    Settings,
    Quit,
}

/// Spawns the translucent Main Menu title overlay and releases cursor grab.
pub fn setup_main_menu(
    mut commands: Commands,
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
                background_color: BackgroundColor(Color::srgba(0.02, 0.04, 0.08, 0.58)),
                z_index: ZIndex::Global(90),
                ..default()
            },
            MainMenuRoot,
        ))
        .with_children(|root| {
            root.spawn(NodeBundle {
                style: Style {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    padding: UiRect::axes(Val::Px(48.0), Val::Px(36.0)),
                    row_gap: Val::Px(14.0),
                    border: UiRect::all(Val::Px(2.0)),
                    min_width: Val::Px(360.0),
                    ..default()
                },
                background_color: BackgroundColor(Color::srgba(0.08, 0.10, 0.14, 0.90)),
                border_color: BorderColor(Color::srgb(0.45, 0.62, 0.80)),
                ..default()
            })
            .with_children(|card| {
                card.spawn(TextBundle::from_section(
                    "CAVEGAME",
                    TextStyle {
                        font_size: 42.0,
                        color: Color::srgb(0.92, 0.96, 1.0),
                        ..default()
                    },
                ));

                card.spawn(TextBundle::from_section(
                    "Rust + Bevy 0.14 Hardcore Voxel Survival Engine",
                    TextStyle {
                        font_size: 13.0,
                        color: Color::srgb(0.65, 0.74, 0.84),
                        ..default()
                    },
                ));

                // Spacer
                card.spawn(NodeBundle {
                    style: Style {
                        height: Val::Px(10.0),
                        ..default()
                    },
                    ..default()
                });

                let buttons = [
                    ("PLAY / RESUME WORLD", MainMenuAction::Play),
                    ("SETTINGS", MainMenuAction::Settings),
                    ("QUIT", MainMenuAction::Quit),
                ];

                for (label, action) in buttons {
                    card.spawn((
                        ButtonBundle {
                            style: Style {
                                width: Val::Px(260.0),
                                height: Val::Px(44.0),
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
                            label,
                            TextStyle {
                                font_size: 16.0,
                                color: Color::WHITE,
                                ..default()
                            },
                        ));
                    });
                }

                card.spawn(TextBundle::from_section(
                    "[TAB] Settings/Menu | [F3] Debug (N: Season, M: Weather) | [E] Inventory",
                    TextStyle {
                        font_size: 11.0,
                        color: Color::srgb(0.55, 0.62, 0.70),
                        ..default()
                    },
                ));
            });
        });
}

/// Handles Main Menu button hover feedback and click actions.
pub fn update_main_menu(
    mut q_buttons: Query<(&Interaction, &MainMenuAction, &mut BackgroundColor, &mut BorderColor), Changed<Interaction>>,
    mut next_state: ResMut<NextState<GameState>>,
    mut return_state: ResMut<SettingsReturnState>,
    mut exit_writer: EventWriter<AppExit>,
    mut sfx: EventWriter<PlaySfxEvent>,
) {
    for (interaction, &action, mut bg, mut border) in q_buttons.iter_mut() {
        match *interaction {
            Interaction::Pressed => {
                sfx.send(PlaySfxEvent::new(SfxKind::UiClick));
                match action {
                    MainMenuAction::Play => next_state.set(GameState::InGame),
                    MainMenuAction::Settings => {
                        return_state.0 = GameState::MainMenu;
                        next_state.set(GameState::Settings);
                    }
                    MainMenuAction::Quit => {
                        exit_writer.send(AppExit::Success);
                    }
                }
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
}

/// Despawns the Main Menu overlay when leaving `GameState::MainMenu`.
pub fn cleanup_main_menu(mut commands: Commands, q_root: Query<Entity, With<MainMenuRoot>>) {
    for ent in q_root.iter() {
        commands.entity(ent).despawn_recursive();
    }
}
