//! Microclimate shelter enclosure detection and bounded 3D thermal BFS (MOD.md Layer 4).
//!
//! Distinguishes open-sky exposure from roofed overhangs and enclosed rooms/caves,
//! propagates heat from `Torch` and `PitKilnLit` through air while respecting solid wall
//! occlusion, and stabilizes indoor temperature for `PlayerVitals`.

use bevy::prelude::*;
use std::collections::{HashSet, VecDeque};

use crate::world::{BlockType, WorldManager};

/// Maximum Manhattan search radius (in blocks) for thermal heat-source BFS.
pub const THERMAL_BFS_RADIUS: i32 = 8;

/// Degree of physical shelter surrounding a world position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShelterLevel {
    /// Open to the sky; exposed to rain, snow, windchill, and direct sun.
    Exposed,
    /// Overhead solid cover blocks rain/snow and direct sun, but open on sides.
    Roofed,
    /// Overhead cover plus at least 3 enclosing walls (cabin or cave); retains heat and insulates.
    Enclosed,
}

impl ShelterLevel {
    /// Human-readable label for F3 debug display.
    #[inline(always)]
    pub fn display_name(self) -> &'static str {
        match self {
            ShelterLevel::Exposed => "Exposed",
            ShelterLevel::Roofed => "Roofed",
            ShelterLevel::Enclosed => "Enclosed",
        }
    }
}

/// Complete microclimate readout combining shelter insulation and thermal heat-source BFS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MicroclimateSample {
    /// Detected enclosure level (`Exposed`, `Roofed`, or `Enclosed`).
    pub shelter: ShelterLevel,
    /// Temperature increase in °C contributed by nearby unobstructed heat sources.
    pub heat_bonus_c: f32,
    /// Final effective local air temperature in °C experienced by the player.
    pub effective_temp_c: f32,
}

/// Returns base thermal output (°C at 0 distance) for heat-emitting blocks.
#[inline(always)]
pub fn block_heat_output_c(block: BlockType) -> f32 {
    match block {
        BlockType::PitKilnLit => 22.0,
        b if b.is_torch() => 12.0,
        _ => 0.0,
    }
}

/// Detects whether `pos` (typically player eye position) is `Exposed`, `Roofed`, or `Enclosed`.
pub fn detect_shelter(world: &WorldManager, pos: IVec3) -> ShelterLevel {
    let mut has_roof = false;
    for dy in 1..=16 {
        let above = pos + IVec3::new(0, dy, 0);
        if world.get_block_global(above).is_solid() {
            has_roof = true;
            break;
        }
    }

    if !has_roof && world.get_sky_light_global(pos) >= 13 {
        return ShelterLevel::Exposed;
    }

    // Count cardinal walls enclosing the space within 8 blocks
    let dirs = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];
    let mut enclosed_sides = 0u8;
    for dir in dirs {
        for dist in 1..=8 {
            let p = pos + dir * dist;
            if world.get_block_global(p).is_solid() {
                enclosed_sides += 1;
                break;
            }
        }
    }

    if enclosed_sides >= 3 {
        ShelterLevel::Enclosed
    } else if has_roof {
        ShelterLevel::Roofed
    } else {
        ShelterLevel::Exposed
    }
}

/// Runs a bounded 3D breadth-first search from `origin` through non-opaque cells to measure
/// nearby thermal heat sources while respecting solid wall occlusion.
pub fn compute_heat_bfs(world: &WorldManager, origin: IVec3, max_radius: i32) -> f32 {
    let mut visited = HashSet::with_capacity(256);
    let mut queue = VecDeque::with_capacity(128);
    visited.insert(origin);
    queue.push_back((origin, 0i32));

    let mut max_single = 0.0f32;
    let mut extra_sum = 0.0f32;

    const OFFSETS: [IVec3; 6] = [
        IVec3::X,
        IVec3::NEG_X,
        IVec3::Y,
        IVec3::NEG_Y,
        IVec3::Z,
        IVec3::NEG_Z,
    ];

    while let Some((curr, dist)) = queue.pop_front() {
        let block = world.get_block_global(curr);
        let base_heat = block_heat_output_c(block);
        if base_heat > 0.0 {
            let falloff = (1.0 - (dist as f32) / (max_radius as f32 + 1.0)).clamp(0.0, 1.0);
            let contrib = base_heat * falloff;
            if contrib > max_single {
                extra_sum += max_single;
                max_single = contrib;
            } else {
                extra_sum += contrib;
            }
        }

        if dist >= max_radius {
            continue;
        }

        // Solid opaque blocks (other than the origin itself) block thermal airflow
        if dist > 0 && block.is_opaque() {
            continue;
        }

        for offset in OFFSETS {
            let next = curr + offset;
            if visited.insert(next) {
                queue.push_back((next, dist + 1));
            }
        }
    }

    (max_single + extra_sum * 0.35).min(28.0)
}

/// Evaluates shelter insulation and thermal BFS heat contribution at `pos`.
pub fn evaluate_microclimate(
    world: &WorldManager,
    pos: IVec3,
    ambient_temp_c: f32,
) -> MicroclimateSample {
    let shelter = detect_shelter(world, pos);
    let raw_heat = compute_heat_bfs(world, pos, THERMAL_BFS_RADIUS);

    let (insulation_blend, heat_retention) = match shelter {
        ShelterLevel::Enclosed => (0.35, 1.35),
        ShelterLevel::Roofed => (0.15, 1.10),
        ShelterLevel::Exposed => (0.0, 1.0),
    };

    // Enclosed shelters / caves buffer extreme cold and heat toward comfortable ~16°C
    let buffered_ambient = ambient_temp_c + (16.0 - ambient_temp_c) * insulation_blend;
    let heat_bonus_c = (raw_heat * heat_retention).min(32.0);
    let effective_temp_c = buffered_ambient + heat_bonus_c;

    MicroclimateSample {
        shelter,
        heat_bonus_c,
        effective_temp_c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::ChunkLightBuffer;
    use crate::world::generator::ChunkBuffer;
    use crate::world::ChunkEntry;

    fn make_air_world_at_y260() -> WorldManager {
        let mut wm = WorldManager::default();
        let chunk_pos = IVec3::new(0, 8, 0); // Y = 256..288
        let mut light_buf = ChunkLightBuffer::default();
        light_buf.light_data.fill(0xF0); // sky_light = 15 everywhere
        wm.chunks.insert(
            chunk_pos,
            ChunkEntry {
                buffer: std::sync::Arc::new(ChunkBuffer {
                    blocks: [BlockType::Air; 32768],
                }),
                light_buffer: std::sync::Arc::new(light_buf),
                fluid_buffer: None,
                entity: None,
                is_modified: false,
                is_lighting_ready: true,
            },
        );
        wm
    }

    fn set_block_direct(wm: &mut WorldManager, pos: IVec3, block: BlockType) {
        let (cp, lp) = WorldManager::global_to_chunk_pos(pos);
        if let Some(entry) = wm.chunks.get_mut(&cp) {
            let idx = crate::utils::math::voxel_pos_to_index(lp.x as usize, lp.y as usize, lp.z as usize);
            std::sync::Arc::make_mut(&mut entry.buffer).blocks[idx] = block;
        }
    }

    #[test]
    fn test_shelter_detection_exposed_roofed_and_enclosed() {
        let mut wm = make_air_world_at_y260();
        let pos = IVec3::new(16, 260, 16);

        assert_eq!(detect_shelter(&wm, pos), ShelterLevel::Exposed);

        // Add overhead roof only
        set_block_direct(&mut wm, pos + IVec3::new(0, 3, 0), BlockType::Stone);
        assert_eq!(detect_shelter(&wm, pos), ShelterLevel::Roofed);

        // Add 3 surrounding walls -> Enclosed shelter
        set_block_direct(&mut wm, pos + IVec3::new(3, 0, 0), BlockType::Stone);
        set_block_direct(&mut wm, pos + IVec3::new(-3, 0, 0), BlockType::Stone);
        set_block_direct(&mut wm, pos + IVec3::new(0, 0, 3), BlockType::Stone);
        assert_eq!(detect_shelter(&wm, pos), ShelterLevel::Enclosed);
    }

    #[test]
    fn test_thermal_bfs_heats_open_room_and_respects_solid_wall_occlusion() {
        let mut wm = make_air_world_at_y260();
        let origin = IVec3::new(16, 260, 16);
        let kiln_pos = IVec3::new(18, 260, 16); // 2 blocks away

        assert_eq!(compute_heat_bfs(&wm, origin, THERMAL_BFS_RADIUS), 0.0);

        set_block_direct(&mut wm, kiln_pos, BlockType::PitKilnLit);
        let open_heat = compute_heat_bfs(&wm, origin, THERMAL_BFS_RADIUS);
        assert!(open_heat > 12.0, "Lit Pit Kiln 2 blocks away must provide strong warmth: {}", open_heat);

        // Seal kiln inside a 3x3x3 stone box surrounding kiln_pos so no air path reaches origin
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if dx == 0 && dy == 0 && dz == 0 {
                        continue;
                    }
                    set_block_direct(&mut wm, kiln_pos + IVec3::new(dx, dy, dz), BlockType::Stone);
                }
            }
        }
        let blocked_heat = compute_heat_bfs(&wm, origin, THERMAL_BFS_RADIUS);
        assert_eq!(blocked_heat, 0.0, "Solid stone enclosure must block thermal BFS heat bleeding");
    }

    #[test]
    fn test_enclosed_shelter_insulates_winter_cold_and_boosts_heat() {
        let mut wm = make_air_world_at_y260();
        let pos = IVec3::new(16, 260, 16);
        set_block_direct(&mut wm, pos + IVec3::new(1, 0, 0), BlockType::Torch);

        let outdoor = evaluate_microclimate(&wm, pos, -14.0);
        assert_eq!(outdoor.shelter, ShelterLevel::Exposed);

        // Enclose with roof + 3 walls
        set_block_direct(&mut wm, pos + IVec3::new(0, 2, 0), BlockType::OakLog);
        set_block_direct(&mut wm, pos + IVec3::new(3, 0, 0), BlockType::OakLog);
        set_block_direct(&mut wm, pos + IVec3::new(-3, 0, 0), BlockType::OakLog);
        set_block_direct(&mut wm, pos + IVec3::new(0, 0, 3), BlockType::OakLog);

        let indoor = evaluate_microclimate(&wm, pos, -14.0);
        assert_eq!(indoor.shelter, ShelterLevel::Enclosed);
        assert!(
            indoor.effective_temp_c > outdoor.effective_temp_c + 10.0,
            "Enclosed shelter with torch must be substantially warmer than outdoors ({} vs {})",
            indoor.effective_temp_c,
            outdoor.effective_temp_c
        );
    }
}
