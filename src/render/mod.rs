pub mod greedy;
pub mod textures;
pub mod texture_array;
pub mod material;
pub mod particles;
pub mod lod;
pub mod sky;
pub mod weather;

use bevy::prelude::*;
use textures::TexturePlugin;
use material::VoxelMaterial;

pub struct RenderPlugin;

impl Plugin for RenderPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(TexturePlugin)
           .add_plugins(particles::ParticlesPlugin)
           .add_plugins(lod::LODPlugin)
           .add_plugins(sky::SkyPlugin)
           .add_plugins(weather::WeatherRenderPlugin)
           .add_plugins(MaterialPlugin::<VoxelMaterial> {
               prepass_enabled: false,
               ..default()
           })
           .add_systems(Update, (
               greedy::mesh_dirty_chunks,
               greedy::poll_mesh_tasks
           ));
    }
}


