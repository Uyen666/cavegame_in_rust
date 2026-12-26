//! Pit Kiln firing lifecycle for Layer 4 Pottery Age (MOD.md Layer 4).
//!
//! Players place an unfired clay vessel (`UnfiredJug` / `UnfiredBowl`) into a `PitKiln`,
//! ignite it with a `Torch` or `Flint` (`PitKilnLit`, emitting 14-level light & heat),
//! and retrieve fired `CeramicJugEmpty` / `CeramicBowl` drops once firing completes.

use bevy::prelude::*;
use std::collections::HashMap;

use crate::item::{ItemRegistry, ItemStack, ItemType};
use crate::render::particles::ParticleManager;
use crate::world::{BlockType, WorldManager};

/// Duration in real seconds required to fire an unfired clay vessel in a lit Pit Kiln.
pub const PIT_KILN_BURN_SECONDS: f32 = 20.0;

/// Active state of a single Pit Kiln placed in the world.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PitKilnEntry {
    /// Fired ceramic item produced when firing finishes.
    pub product: ItemType,
    /// Whether the kiln has been ignited.
    pub is_lit: bool,
    /// Remaining firing time in seconds.
    pub remaining_secs: f32,
    /// Accumulator for periodic smoke/ember particles.
    pub particle_timer: f32,
}

/// Global registry tracking placed Pit Kilns and their firing progress.
#[derive(Resource, Default, Debug, Clone)]
pub struct PitKilnManager {
    pub kilns: HashMap<IVec3, PitKilnEntry>,
}

impl PitKilnManager {
    /// Registers a newly built unlit Pit Kiln holding the target `product`.
    pub fn register_unlit(&mut self, pos: IVec3, product: ItemType) {
        self.kilns.insert(
            pos,
            PitKilnEntry {
                product,
                is_lit: false,
                remaining_secs: PIT_KILN_BURN_SECONDS,
                particle_timer: 0.0,
            },
        );
    }

    /// Ignites an unlit Pit Kiln at `pos`, returning `true` if ignition occurred.
    pub fn ignite(&mut self, pos: IVec3) -> bool {
        if let Some(entry) = self.kilns.get_mut(&pos) {
            if !entry.is_lit {
                entry.is_lit = true;
                entry.remaining_secs = PIT_KILN_BURN_SECONDS;
                entry.particle_timer = 0.0;
                return true;
            }
        }
        false
    }

    /// Removes a Pit Kiln record (e.g. when mined early or completed).
    pub fn remove(&mut self, pos: IVec3) -> Option<PitKilnEntry> {
        self.kilns.remove(&pos)
    }

    /// Advances all lit kilns by `dt`, returning `(pos, product)` for every kiln that finished.
    pub fn tick(&mut self, dt: f32) -> Vec<(IVec3, ItemType)> {
        let mut completed = Vec::new();
        for (&pos, entry) in self.kilns.iter_mut() {
            if !entry.is_lit {
                continue;
            }
            entry.remaining_secs -= dt;
            entry.particle_timer += dt;
            if entry.remaining_secs <= 0.0 {
                completed.push((pos, entry.product));
            }
        }
        for &(pos, _) in &completed {
            self.kilns.remove(&pos);
        }
        completed
    }
}

/// Bevy ECS system driving active Pit Kilns: emits smoke/embers and yields fired ceramics on completion.
pub fn pit_kiln_tick_system(
    mut commands: Commands,
    time: Res<Time>,
    mut kiln_mgr: ResMut<PitKilnManager>,
    mut world: ResMut<WorldManager>,
    mut particle_mgr: ResMut<ParticleManager>,
    mut actionbar: Option<ResMut<crate::ui::hud::ActionbarMessage>>,
    mut meshes: ResMut<Assets<Mesh>>,
    gt: Res<crate::render::textures::GameTextures>,
    registry: Res<ItemRegistry>,
) {
    let dt = time.delta_seconds().min(0.1);
    if dt <= 0.0 || kiln_mgr.kilns.is_empty() {
        return;
    }

    // Emit periodic smoke and warm ember particles above lit kilns
    for (&pos, entry) in kiln_mgr.kilns.iter_mut() {
        if entry.is_lit && entry.particle_timer >= 0.45 {
            entry.particle_timer = 0.0;
            let top = pos.as_vec3() + Vec3::new(0.5, 1.08, 0.5);
            particle_mgr.spawn_debris(top, Color::srgb_u8(255, 130, 30), 2);
            particle_mgr.spawn_debris(top + Vec3::Y * 0.15, Color::srgb_u8(85, 85, 90), 2);
        }
    }

    let completed = kiln_mgr.tick(dt);
    for (pos, product) in completed {
        let current_block = world.get_block_global(pos);
        if current_block == BlockType::PitKilnLit || current_block == BlockType::PitKiln {
            world.set_block_global(pos, BlockType::Air, &mut commands);
            crate::world::fluid::wake_up_fluids_in_radius(&mut world, pos);
        }

        let drop_pos = pos.as_vec3() + Vec3::new(0.5, 0.55, 0.5);
        particle_mgr.spawn_debris(drop_pos, Color::srgb_u8(255, 210, 60), 16);

        if gt.ready {
            crate::item::spawn_item_drop(
                &mut commands,
                &mut *meshes,
                gt.material.clone(),
                ItemStack::new(product, 1, &registry),
                drop_pos,
                Vec3::new(0.0, 2.8, 0.0),
                Some(&world),
            );
        }
        println!(
            "[PitKiln] Firing complete at ({}, {}, {})! Produced {:?}.",
            pos.x, pos.y, pos.z, product
        );
        if let Some(ref mut bar) = actionbar {
            bar.show(
                format!("Pit Kiln complete! Pick up your {:?} (right-click water to fill).", product),
                5.0,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pit_kiln_register_ignite_and_complete() {
        let mut mgr = PitKilnManager::default();
        let pos = IVec3::new(4, 260, -2);
        mgr.register_unlit(pos, ItemType::CeramicJugEmpty);

        // Unlit kiln does not finish while ticking
        assert!(mgr.tick(30.0).is_empty());
        assert!(mgr.kilns.contains_key(&pos));

        // Igniting activates countdown
        assert!(mgr.ignite(pos));
        assert!(!mgr.ignite(pos), "Already-lit kiln should not re-ignite");

        assert!(mgr.tick(10.0).is_empty());
        let done = mgr.tick(12.0);
        assert_eq!(done, vec![(pos, ItemType::CeramicJugEmpty)]);
        assert!(!mgr.kilns.contains_key(&pos));
    }
}
