//! 5x5 Clay Forming crafting interface (Layer 4 Pottery Age, MOD.md).
//!
//! Holding >= 2 `ItemType::Clay` and crouch+right-clicking (or right-clicking air) opens
//! this 5x5 molding grid to sculpt `UnfiredJug` or `UnfiredBowl` vessels for Pit Kiln firing.

use bevy::prelude::*;
use bevy::window::{CursorGrabMode, PrimaryWindow};
use crate::item::{Inventory, ItemRegistry, ItemStack, ItemType};
use crate::render::particles::ParticleManager;
use crate::GameState;

/// 5x5 pattern for sculpting an Unfired Ceramic Jug (narrow neck, round belly, flat base).
pub const CLAY_JUG_PATTERN: [[bool; 5]; 5] = [
    [false, true,  false, true,  false],
    [false, true,  true,  true,  false],
    [true,  true,  true,  true,  true ],
    [true,  true,  true,  true,  true ],
    [false, true,  true,  true,  false],
];

/// 5x5 pattern for sculpting an Unfired Ceramic Bowl (open rim, curved base).
pub const CLAY_BOWL_PATTERN: [[bool; 5]; 5] = [
    [false, false, false, false, false],
    [true,  false, false, false, true ],
    [true,  true,  false, true,  true ],
    [true,  true,  true,  true,  true ],
    [false, true,  true,  true,  false],
];

/// Available 5x5 clay vessel sculpting recipes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClayRecipe {
    Jug,
    Bowl,
}

impl ClayRecipe {
    pub const ALL: [Self; 2] = [Self::Jug, Self::Bowl];

    /// Human-readable recipe label for UI tabs and status prompts.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Jug => "Ceramic Jug",
            Self::Bowl => "Ceramic Bowl",
        }
    }

    /// Output unfired vessel item awarded upon completing this recipe.
    pub fn output_item(self) -> ItemType {
        match self {
            Self::Jug => ItemType::UnfiredJug,
            Self::Bowl => ItemType::UnfiredBowl,
        }
    }

    /// Target 5x5 boolean matrix (`true` = keep clay, `false` = pinch away).
    pub fn pattern(self) -> [[bool; 5]; 5] {
        match self {
            Self::Jug => CLAY_JUG_PATTERN,
            Self::Bowl => CLAY_BOWL_PATTERN,
        }
    }

    /// Total number of waste clay cells to remove for this recipe.
    pub fn waste_count(self) -> usize {
        let pat = self.pattern();
        (0..5)
            .flat_map(|r| (0..5).map(move |c| (r, c)))
            .filter(|&(r, c)| !pat[r][c])
            .count()
    }
}

/// Interactive state for the 5x5 Clay Forming modal screen.
#[derive(Resource, Debug, Clone)]
pub struct ClayFormingState {
    pub is_open: bool,
    pub active_recipe: ClayRecipe,
    pub grid: [[bool; 5]; 5],
}

impl Default for ClayFormingState {
    fn default() -> Self {
        Self {
            is_open: false,
            active_recipe: ClayRecipe::Jug,
            grid: [[true; 5]; 5],
        }
    }
}

impl ClayFormingState {
    /// Resets the 5x5 clay slab to a full solid lump.
    pub fn reset_grid(&mut self) {
        self.grid = [[true; 5]; 5];
    }

    /// Returns `true` when the current sculpted slab matches the active recipe pattern.
    pub fn matches_active_recipe(&self) -> bool {
        self.grid == self.active_recipe.pattern()
    }
}

#[derive(Component)]
pub struct ClayFormingRootNode;

#[derive(Component)]
struct ClayCellButton {
    row: usize,
    col: usize,
}

#[derive(Component)]
struct ClayCellMarkerText {
    row: usize,
    col: usize,
}

#[derive(Component)]
struct ClayRecipeTabButton {
    recipe: ClayRecipe,
}

#[derive(Component)]
struct ClayStatusText;

#[derive(Component)]
struct ClaySubtitleText;

/// Plugin managing the 5x5 Clay Forming crafting screen.
pub struct ClayFormingPlugin;

impl Plugin for ClayFormingPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ClayFormingState>()
            .add_systems(OnEnter(GameState::InGame), setup_clay_forming_ui)
            .add_systems(OnExit(GameState::InGame), cleanup_clay_forming_ui)
            .add_systems(
                Update,
                (
                    handle_clay_forming_escape,
                    handle_clay_recipe_tab_clicks,
                    handle_clay_cell_clicks,
                    update_clay_forming_visuals,
                )
                    .run_if(in_state(GameState::InGame)),
            );
    }
}

fn setup_clay_forming_ui(mut commands: Commands) {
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
                background_color: BackgroundColor(Color::srgba(0.03, 0.04, 0.06, 0.72)),
                visibility: Visibility::Hidden,
                z_index: ZIndex::Global(60),
                ..default()
            },
            ClayFormingRootNode,
        ))
        .with_children(|root| {
            root.spawn(NodeBundle {
                style: Style {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    padding: UiRect::all(Val::Px(22.0)),
                    row_gap: Val::Px(12.0),
                    border: UiRect::all(Val::Px(2.0)),
                    ..default()
                },
                background_color: BackgroundColor(Color::srgba(0.11, 0.13, 0.16, 0.96)),
                border_color: BorderColor(Color::srgb(0.46, 0.58, 0.72)),
                ..default()
            })
            .with_children(|panel| {
                panel.spawn(TextBundle::from_section(
                    "CLAY FORMING (5x5 VESSEL MOLD)",
                    TextStyle {
                        font_size: 20.0,
                        color: Color::srgb(0.82, 0.90, 0.98),
                        ..default()
                    },
                ));

                panel.spawn((
                    TextBundle::from_section(
                        "Pinch away red 'x' waste clay to sculpt an Unfired Ceramic Jug (Costs 2 Clay)",
                        TextStyle {
                            font_size: 13.0,
                            color: Color::srgb(0.70, 0.76, 0.84),
                            ..default()
                        },
                    ),
                    ClaySubtitleText,
                ));

                // Recipe selector tabs
                panel
                    .spawn(NodeBundle {
                        style: Style {
                            flex_direction: FlexDirection::Row,
                            column_gap: Val::Px(8.0),
                            ..default()
                        },
                        ..default()
                    })
                    .with_children(|tabs| {
                        for recipe in ClayRecipe::ALL {
                            tabs.spawn((
                                ButtonBundle {
                                    style: Style {
                                        padding: UiRect::axes(Val::Px(14.0), Val::Px(6.0)),
                                        border: UiRect::all(Val::Px(2.0)),
                                        ..default()
                                    },
                                    background_color: BackgroundColor(Color::srgb(0.18, 0.22, 0.28)),
                                    border_color: BorderColor(Color::srgb(0.42, 0.52, 0.64)),
                                    ..default()
                                },
                                ClayRecipeTabButton { recipe },
                            ))
                            .with_children(|btn| {
                                btn.spawn(TextBundle::from_section(
                                    recipe.display_name(),
                                    TextStyle {
                                        font_size: 13.0,
                                        color: Color::WHITE,
                                        ..default()
                                    },
                                ));
                            });
                        }
                    });

                // 5x5 Clay Slab Grid
                panel
                    .spawn(NodeBundle {
                        style: Style {
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(5.0),
                            padding: UiRect::all(Val::Px(10.0)),
                            ..default()
                        },
                        background_color: BackgroundColor(Color::srgba(0.06, 0.08, 0.10, 0.85)),
                        ..default()
                    })
                    .with_children(|grid_root| {
                        for row in 0..5 {
                            grid_root
                                .spawn(NodeBundle {
                                    style: Style {
                                        flex_direction: FlexDirection::Row,
                                        column_gap: Val::Px(5.0),
                                        ..default()
                                    },
                                    ..default()
                                })
                                .with_children(|row_node| {
                                    for col in 0..5 {
                                        row_node
                                            .spawn((
                                                ButtonBundle {
                                                    style: Style {
                                                        width: Val::Px(48.0),
                                                        height: Val::Px(48.0),
                                                        justify_content: JustifyContent::Center,
                                                        align_items: AlignItems::Center,
                                                        border: UiRect::all(Val::Px(2.0)),
                                                        ..default()
                                                    },
                                                    background_color: BackgroundColor(Color::srgb(0.56, 0.60, 0.66)),
                                                    border_color: BorderColor(Color::srgb(0.35, 0.55, 0.72)),
                                                    ..default()
                                                },
                                                ClayCellButton { row, col },
                                            ))
                                            .with_children(|cell| {
                                                cell.spawn((
                                                    TextBundle::from_section(
                                                        "",
                                                        TextStyle {
                                                            font_size: 18.0,
                                                            color: Color::srgb(0.95, 0.35, 0.30),
                                                            ..default()
                                                        },
                                                    ),
                                                    ClayCellMarkerText { row, col },
                                                ));
                                            });
                                    }
                                });
                        }
                    });

                panel.spawn((
                    TextBundle::from_section(
                        "Progress: 0/0 | [ESC] Close",
                        TextStyle {
                            font_size: 13.0,
                            color: Color::srgb(0.85, 0.88, 0.92),
                            ..default()
                        },
                    ),
                    ClayStatusText,
                ));
            });
        });
}

fn cleanup_clay_forming_ui(
    mut commands: Commands,
    q_root: Query<Entity, With<ClayFormingRootNode>>,
) {
    for ent in q_root.iter() {
        commands.entity(ent).despawn_recursive();
    }
}

fn close_clay_forming(
    state: &mut ClayFormingState,
    q_root: &mut Query<&mut Visibility, With<ClayFormingRootNode>>,
    q_win: &mut Query<&mut Window, With<PrimaryWindow>>,
) {
    state.is_open = false;
    if let Ok(mut vis) = q_root.get_single_mut() {
        *vis = Visibility::Hidden;
    }
    if let Ok(mut win) = q_win.get_single_mut() {
        if win.focused {
            let center = Vec2::new(win.width() * 0.5, win.height() * 0.5);
            win.set_cursor_position(Some(center));
            win.cursor.grab_mode = CursorGrabMode::Locked;
            win.cursor.visible = false;
        }
    }
}

fn handle_clay_forming_escape(
    keys: Res<ButtonInput<KeyCode>>,
    mut state: ResMut<ClayFormingState>,
    mut q_root: Query<&mut Visibility, With<ClayFormingRootNode>>,
    mut q_win: Query<&mut Window, With<PrimaryWindow>>,
) {
    if !state.is_open {
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        close_clay_forming(&mut state, &mut q_root, &mut q_win);
    }
}

fn handle_clay_recipe_tab_clicks(
    mut state: ResMut<ClayFormingState>,
    q_tabs: Query<(&Interaction, &ClayRecipeTabButton), Changed<Interaction>>,
) {
    if !state.is_open {
        return;
    }
    for (interaction, tab) in q_tabs.iter() {
        if *interaction == Interaction::Pressed && state.active_recipe != tab.recipe {
            state.active_recipe = tab.recipe;
            state.reset_grid();
        }
    }
}

fn handle_clay_cell_clicks(
    mut state: ResMut<ClayFormingState>,
    q_cells: Query<(&Interaction, &ClayCellButton), Changed<Interaction>>,
    mut q_player: Query<(&Transform, &mut Inventory), With<crate::player::Player>>,
    registry: Res<ItemRegistry>,
    mut particle_mgr: ResMut<ParticleManager>,
    mut sfx: EventWriter<crate::audio::PlaySfxEvent>,
    mut actionbar: ResMut<crate::ui::hud::ActionbarMessage>,
    mut q_root: Query<&mut Visibility, With<ClayFormingRootNode>>,
    mut q_win: Query<&mut Window, With<PrimaryWindow>>,
) {
    if !state.is_open {
        return;
    }

    let mut modified = false;
    for (interaction, cell) in q_cells.iter() {
        if *interaction == Interaction::Pressed && state.grid[cell.row][cell.col] {
            state.grid[cell.row][cell.col] = false;
            modified = true;
            sfx.send(crate::audio::PlaySfxEvent::with_params(
                crate::audio::SfxKind::ClaySquish,
                0.7,
                0.92 + (cell.row + cell.col) as f32 * 0.025,
            ));

            if let Ok((tf, _)) = q_player.get_single() {
                particle_mgr.spawn_debris(
                    tf.translation + Vec3::new(0.0, 1.4, 0.0),
                    Color::srgb(0.60, 0.64, 0.70),
                    4,
                );
            }
        }
    }

    if modified && state.matches_active_recipe() {
        let output = state.active_recipe.output_item();
        let name = state.active_recipe.display_name();
        if let Ok((tf, mut inv)) = q_player.get_single_mut() {
            if inv.consume_item(ItemType::Clay, 2) {
                inv.add_item(ItemStack::new(output, 1, &registry), &registry);
                particle_mgr.spawn_debris(
                    tf.translation + Vec3::new(0.0, 1.5, 0.0),
                    Color::srgb(1.0, 0.85, 0.25),
                    14,
                );
                println!(
                    "[ClayForming] Sculpted Unfired {}! Place on ground to form a Pit Kiln, then ignite with Torch/Flint.",
                    name
                );
                actionbar.show(
                    format!("Sculpted Unfired {}! Right-click ground to build Pit Kiln, then ignite with Torch/Flint.", name),
                    5.0,
                );
            } else {
                println!("[ClayForming] Not enough Clay (need 2 Clay)!");
                actionbar.show("Not enough Clay (need 2 Clay)!", 3.0);
            }
        }
        state.reset_grid();
        close_clay_forming(&mut state, &mut q_root, &mut q_win);
    }
}

fn update_clay_forming_visuals(
    state: Res<ClayFormingState>,
    mut q_cells: Query<(&ClayCellButton, &mut BackgroundColor, &mut BorderColor), Without<ClayRecipeTabButton>>,
    mut q_markers: Query<(&ClayCellMarkerText, &mut Text), (Without<ClayStatusText>, Without<ClaySubtitleText>)>,
    mut q_tabs: Query<(&ClayRecipeTabButton, &mut BackgroundColor, &mut BorderColor), Without<ClayCellButton>>,
    mut q_status: Query<&mut Text, (With<ClayStatusText>, Without<ClaySubtitleText>, Without<ClayCellMarkerText>)>,
    mut q_sub: Query<&mut Text, (With<ClaySubtitleText>, Without<ClayStatusText>, Without<ClayCellMarkerText>)>,
) {
    if !state.is_open {
        return;
    }

    let pat = state.active_recipe.pattern();
    let total_waste = state.active_recipe.waste_count();
    let mut chipped_waste = 0usize;
    let mut ruined = false;

    for r in 0..5 {
        for c in 0..5 {
            if !pat[r][c] && !state.grid[r][c] {
                chipped_waste += 1;
            }
            if pat[r][c] && !state.grid[r][c] {
                ruined = true;
            }
        }
    }

    for (tab, mut bg, mut border) in q_tabs.iter_mut() {
        if tab.recipe == state.active_recipe {
            *bg = BackgroundColor(Color::srgb(0.28, 0.44, 0.58));
            *border = BorderColor(Color::srgb(0.75, 0.90, 1.0));
        } else {
            *bg = BackgroundColor(Color::srgb(0.16, 0.19, 0.24));
            *border = BorderColor(Color::srgb(0.35, 0.42, 0.50));
        }
    }

    for (cell, mut bg, mut border) in q_cells.iter_mut() {
        let filled = state.grid[cell.row][cell.col];
        let keep = pat[cell.row][cell.col];
        if filled {
            *bg = BackgroundColor(if keep {
                Color::srgb(0.58, 0.63, 0.70)
            } else {
                Color::srgb(0.46, 0.48, 0.54)
            });
            *border = BorderColor(if keep {
                Color::srgb(0.32, 0.76, 0.92)
            } else {
                Color::srgb(0.72, 0.28, 0.26)
            });
        } else {
            *bg = BackgroundColor(Color::srgba(0.08, 0.09, 0.11, 0.45));
            *border = BorderColor(if keep {
                Color::srgb(0.95, 0.20, 0.20)
            } else {
                Color::srgba(0.24, 0.28, 0.34, 0.45)
            });
        }
    }

    for (marker, mut text) in q_markers.iter_mut() {
        let filled = state.grid[marker.row][marker.col];
        let keep = pat[marker.row][marker.col];
        text.sections[0].value = if filled && !keep {
            "x".to_string()
        } else {
            String::new()
        };
    }

    if let Ok(mut sub) = q_sub.get_single_mut() {
        sub.sections[0].value = format!(
            "Pinch away red 'x' waste clay to sculpt an Unfired {} (Costs 2 Clay)",
            state.active_recipe.display_name()
        );
    }

    if let Ok(mut status) = q_status.get_single_mut() {
        if ruined {
            status.sections[0].value =
                "Ruined! Switch recipe tab or press [ESC] to reset slab.".to_string();
        } else {
            status.sections[0].value = format!(
                "Progress: {}/{} Pinched | [ESC] Close",
                chipped_waste, total_waste
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clay_forming_recipes_match_exact_patterns() {
        for recipe in ClayRecipe::ALL {
            let mut state = ClayFormingState::default();
            state.active_recipe = recipe;
            assert!(!state.matches_active_recipe(), "Full 5x5 slab must not immediately match");
            state.grid = recipe.pattern();
            assert!(state.matches_active_recipe(), "{:?} pattern must match", recipe);
            assert!(recipe.waste_count() > 0);
        }
    }
}
