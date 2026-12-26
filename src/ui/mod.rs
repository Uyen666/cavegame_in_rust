pub mod main_menu;
pub mod hud;
pub mod settings;
pub mod debug;
pub mod inventory;
pub mod knapping;
pub mod clay_forming;
use bevy::prelude::*;
use crate::GameState;

pub struct UiPlugin;

impl Plugin for UiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<settings::SettingsReturnState>()
           .init_resource::<hud::ActionbarMessage>()
           .add_plugins(debug::DebugUiPlugin)
           .add_plugins(inventory::InventoryUiPlugin)
           .add_plugins(knapping::KnappingPlugin)
           .add_plugins(clay_forming::ClayFormingPlugin)
           .add_systems(Startup, (hud::setup_ui_3d_preview, hud::setup_item_icons).chain())
           .add_systems(OnEnter(GameState::MainMenu), main_menu::setup_main_menu)
           .add_systems(OnExit(GameState::MainMenu), main_menu::cleanup_main_menu)
           .add_systems(Update, main_menu::update_main_menu.run_if(in_state(GameState::MainMenu)))
           
           .add_systems(OnEnter(GameState::InGame), (hud::setup_crosshair, hud::setup_hotbar_ui))
           .add_systems(OnExit(GameState::InGame), (hud::cleanup_crosshair, hud::cleanup_hotbar_ui))
           .add_systems(
               Update,
               (
                   hud::update_crosshair,
                   hud::update_hotbar_ui,
                   hud::update_vitals_hud,
                   hud::update_actionbar_hud,
                   settings::toggle_ingame_settings_hotkey,
               ).run_if(in_state(GameState::InGame))
           )
           .add_systems(Update, hud::manage_ui_camera_sleep)
           
           .add_systems(OnEnter(GameState::Settings), settings::setup_settings)
           .add_systems(OnExit(GameState::Settings), settings::cleanup_settings)
           .add_systems(Update, settings::update_settings.run_if(in_state(GameState::Settings)));
    }
}
