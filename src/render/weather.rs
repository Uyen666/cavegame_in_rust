//! Local frustum precipitation particle pool (rain streaks & drifting snowflakes)
//! with zero-allocation recycling and O(1) roof/cave sky-light occlusion.

use bevy::prelude::*;
use crate::world::calendar::GameCalendar;
use crate::world::weather::{effective_weather_at, WeatherState, WeatherType};
use crate::world::{DayNightCycle, WorldManager};
use crate::GameState;

const PRECIP_POOL_SIZE: usize = 320;
const BOX_HALF_XZ: f32 = 16.0;
const BOX_MIN_Y: f32 = -5.0;
const BOX_MAX_Y: f32 = 15.0;

#[derive(Clone, Copy, Debug)]
struct PrecipDrop {
    pos: Vec3,
    phase: f32,
    speed_scale: f32,
}

#[derive(Resource)]
struct PrecipitationPool {
    drops: Vec<PrecipDrop>,
    initialized: bool,
    rng_state: u32,
}

impl Default for PrecipitationPool {
    fn default() -> Self {
        Self {
            drops: Vec::with_capacity(PRECIP_POOL_SIZE),
            initialized: false,
            rng_state: 0xA1B2_C3D4,
        }
    }
}

impl PrecipitationPool {
    #[inline]
    fn next_f32(&mut self) -> f32 {
        self.rng_state = self.rng_state.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.rng_state as f32) / (u32::MAX as f32)
    }

    fn ensure_initialized(&mut self, center: Vec3) {
        if self.initialized {
            return;
        }
        self.drops.clear();
        for _ in 0..PRECIP_POOL_SIZE {
            let ox = (self.next_f32() * 2.0 - 1.0) * BOX_HALF_XZ;
            let oz = (self.next_f32() * 2.0 - 1.0) * BOX_HALF_XZ;
            let oy = BOX_MIN_Y + self.next_f32() * (BOX_MAX_Y - BOX_MIN_Y);
            let phase = self.next_f32() * std::f32::consts::TAU;
            let speed_scale = 0.85 + self.next_f32() * 0.35;
            self.drops.push(PrecipDrop {
                pos: center + Vec3::new(ox, oy, oz),
                phase,
                speed_scale,
            });
        }
        self.initialized = true;
    }
}

/// Plugin rendering local weather precipitation (rain streaks & snowflakes) around the camera.
pub struct WeatherRenderPlugin;

impl Plugin for WeatherRenderPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PrecipitationPool>().add_systems(
            Update,
            update_and_render_precipitation.run_if(in_state(GameState::InGame)),
        );
    }
}

fn update_and_render_precipitation(
    time: Res<Time>,
    weather: Res<WeatherState>,
    calendar: Res<GameCalendar>,
    cycle: Res<DayNightCycle>,
    world: Res<WorldManager>,
    q_cam: Query<&GlobalTransform, With<crate::player::PlayerCamera>>,
    mut pool: ResMut<PrecipitationPool>,
    mut gizmos: Gizmos,
) {
    if weather.intensity < 0.05 {
        return;
    }

    let Ok(cam_tf) = q_cam.get_single() else { return; };
    let cam_pos = cam_tf.translation();
    let eye_ivec = IVec3::new(
        cam_pos.x.floor() as i32,
        cam_pos.y.floor() as i32,
        cam_pos.z.floor() as i32,
    );

    // Do not draw atmospheric precipitation while submerged underwater
    if world.get_fluid_global(eye_ivec) > 0 {
        return;
    }

    let season_offset = calendar.temperature_offset_c(cycle.time);
    let climate = world.sample_climate_seasonal(eye_ivec, season_offset);
    let local_weather = effective_weather_at(weather.current, climate.temp_c, climate.rainfall);
    if !local_weather.is_precipitating() {
        return;
    }

    pool.ensure_initialized(cam_pos);

    let dt = time.delta_seconds().min(0.05);
    let elapsed = time.elapsed_seconds();
    let active_count = ((PRECIP_POOL_SIZE as f32) * weather.intensity.clamp(0.0, 1.0)) as usize;

    let is_snow = local_weather == WeatherType::Snow;
    let is_storm = local_weather == WeatherType::Thunderstorm;
    let fall_speed = if is_snow {
        2.1
    } else if is_storm {
        22.0
    } else {
        16.5
    };
    let wind_strength = if is_snow {
        1.1
    } else if is_storm {
        4.2
    } else {
        1.8
    };
    let wind_xz = weather.wind_dir * wind_strength;

    let eff_light = weather.effective_sky_factor(cycle.sky_factor);
    let brightness = (0.28 + 0.72 * eff_light).clamp(0.22, 1.0);
    let rain_col = Color::srgba(
        0.58 * brightness,
        0.72 * brightness,
        0.92 * brightness,
        if is_storm { 0.62 } else { 0.48 },
    );
    let snow_col = Color::srgba(
        0.92 * brightness,
        0.96 * brightness,
        1.00 * brightness,
        0.85,
    );

    let box_span_xz = BOX_HALF_XZ * 2.0;
    let box_span_y = BOX_MAX_Y - BOX_MIN_Y;

    for drop in pool.drops.iter_mut().take(active_count) {
        let sway = if is_snow {
            Vec3::new(
                (elapsed * 1.6 + drop.phase).sin() * 0.8,
                0.0,
                (elapsed * 1.3 + drop.phase * 1.7).cos() * 0.8,
            )
        } else {
            Vec3::ZERO
        };

        let vel = Vec3::new(wind_xz.x, -fall_speed, wind_xz.y) * drop.speed_scale + sway;
        drop.pos += vel * dt;

        // Toroidally wrap drop inside the camera-centered volume (zero allocations)
        let rel = drop.pos - cam_pos;
        if rel.x < -BOX_HALF_XZ {
            drop.pos.x += box_span_xz;
        } else if rel.x > BOX_HALF_XZ {
            drop.pos.x -= box_span_xz;
        }
        if rel.z < -BOX_HALF_XZ {
            drop.pos.z += box_span_xz;
        } else if rel.z > BOX_HALF_XZ {
            drop.pos.z -= box_span_xz;
        }
        if rel.y < BOX_MIN_Y {
            drop.pos.y += box_span_y;
        } else if rel.y > BOX_MAX_Y {
            drop.pos.y -= box_span_y;
        }

        let cell = IVec3::new(
            drop.pos.x.floor() as i32,
            drop.pos.y.floor() as i32,
            drop.pos.z.floor() as i32,
        );

        // Respawn drop at top of volume on solid ground/water impact
        if world.get_block_global(cell).is_solid() || world.get_fluid_global(cell) > 0 {
            drop.pos.y = cam_pos.y + BOX_MAX_Y - (drop.phase * 0.25);
            continue;
        }

        // Shelter / cave / canopy occlusion: only draw drops open to the sky
        if world.get_sky_light_global(cell) < 13 {
            continue;
        }

        if is_snow {
            let r = 0.045;
            gizmos.line(drop.pos - Vec3::X * r, drop.pos + Vec3::X * r, snow_col);
            gizmos.line(drop.pos - Vec3::Y * r, drop.pos + Vec3::Y * r, snow_col);
        } else {
            let streak = vel * 0.042;
            gizmos.line(drop.pos, drop.pos - streak, rain_col);
        }
    }
}
