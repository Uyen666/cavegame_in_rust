//! Astronomical calendar, four-season climate cycle, seasonal foliage palette,
//! and throttled surface water/ice thermodynamic phase changes (MOD.md Layer 2).

use bevy::prelude::*;
use std::f32::consts::TAU;

use crate::world::generator::SEA_LEVEL;
use crate::world::{BlockType, DayNightCycle, WorldManager};

/// Number of in-game days per astronomical year (4 seasons × 12 days = 12 months × 4 days).
pub const DAYS_PER_YEAR: u32 = 48;
/// Days per astronomical season.
pub const DAYS_PER_SEASON: u32 = DAYS_PER_YEAR / 4;
/// Days per calendar month.
pub const DAYS_PER_MONTH: u32 = DAYS_PER_YEAR / 12;

/// Four astronomical seasons driving temperature shifts, foliage color, and freeze/thaw cycles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Season {
    Spring,
    Summer,
    Autumn,
    Winter,
}

impl Season {
    /// Returns a human-readable English display name for HUD and F3 readouts.
    #[inline(always)]
    pub fn display_name(self) -> &'static str {
        match self {
            Season::Spring => "Spring",
            Season::Summer => "Summer",
            Season::Autumn => "Autumn",
            Season::Winter => "Winter",
        }
    }
}

/// Global astronomical calendar resource tracking years, months, days, and seasonal curves.
#[derive(Resource, Debug, Clone)]
pub struct GameCalendar {
    /// Current year (1-indexed).
    pub year: u32,
    /// Zero-based day index within the current year (`0..days_per_year`).
    pub day_of_year: u32,
    /// Total days in one full year (defaults to `48`).
    pub days_per_year: u32,
}

impl Default for GameCalendar {
    fn default() -> Self {
        Self {
            year: 1,
            // Start in Mid Spring (day 6 of 48) for balanced initial spawn climate.
            day_of_year: 6,
            days_per_year: DAYS_PER_YEAR,
        }
    }
}

impl GameCalendar {
    /// Advances the calendar by `days`, wrapping into subsequent years as needed.
    pub fn advance_days(&mut self, days: u32) {
        let len = self.days_per_year.max(4);
        let total = self.day_of_year + days;
        self.year += total / len;
        self.day_of_year = total % len;
    }

    /// Returns the continuous normalized progress through the current year in `[0.0, 1.0)`.
    #[inline]
    pub fn year_fraction(&self, hour_of_day: f32) -> f32 {
        let len = self.days_per_year.max(4) as f32;
        let h = hour_of_day.clamp(0.0, 24.0) / 24.0;
        ((self.day_of_year as f32 + h) / len).rem_euclid(1.0)
    }

    /// Returns the active astronomical season for the current `day_of_year`.
    #[inline]
    pub fn season(&self) -> Season {
        let quarter = (self.day_of_year * 4) / self.days_per_year.max(4);
        match quarter {
            0 => Season::Spring,
            1 => Season::Summer,
            2 => Season::Autumn,
            _ => Season::Winter,
        }
    }

    /// Returns a descriptive sub-season label (e.g., `"Mid Spring"`, `"Late Winter"`).
    pub fn sub_season_name(&self) -> String {
        let len = self.days_per_year.max(4);
        let season_len = (len / 4).max(1);
        let day_in_season = self.day_of_year % season_len;
        let third = (day_in_season * 3) / season_len;
        let prefix = match third {
            0 => "Early",
            1 => "Mid",
            _ => "Late",
        };
        format!("{} {}", prefix, self.season().display_name())
    }

    /// Returns the 1-indexed calendar month (`1..=12`).
    #[inline]
    pub fn month(&self) -> u32 {
        let len = self.days_per_year.max(12);
        ((self.day_of_year * 12) / len).min(11) + 1
    }

    /// Returns the 1-indexed day within the current month (`1..=DAYS_PER_MONTH`).
    #[inline]
    pub fn day_of_month(&self) -> u32 {
        (self.day_of_year % DAYS_PER_MONTH) + 1
    }

    /// Computes the smooth seasonal ambient temperature offset in °C.
    ///
    /// Uses a C∞ curve peaking at `+12.0 °C` in Mid Summer (`frac = 0.375`),
    /// crossing `0.0 °C` in Mid Spring (`0.125`) and Mid Autumn (`0.625`),
    /// and plunging to `-18.0 °C` in Mid Winter (`0.875`).
    #[inline]
    pub fn temperature_offset_c(&self, hour_of_day: f32) -> f32 {
        let frac = self.year_fraction(hour_of_day);
        let c = ((frac - 0.375) * TAU).cos();
        15.0 * c - 3.0 * c * c
    }

    /// Computes the smooth seasonal foliage RGB tint for grass and broadleaf canopies.
    ///
    /// Keyframes:
    /// - Mid Spring (`0.125`): fresh vibrant green `(0.45, 0.78, 0.35)`
    /// - Mid Summer (`0.375`): lush deep summer green `(0.40, 0.72, 0.30)`
    /// - Mid Autumn (`0.625`): warm golden-amber `(0.84, 0.56, 0.22)`
    /// - Mid Winter (`0.875`): muted frost-desaturated olive `(0.48, 0.56, 0.46)`
    #[inline]
    pub fn foliage_tint(&self, hour_of_day: f32) -> Vec3 {
        let frac = self.year_fraction(hour_of_day);
        let shifted = (frac - 0.125).rem_euclid(1.0) * 4.0;
        let seg = (shifted.floor() as usize) % 4;
        let t = shifted.fract();
        // Smoothstep interpolation between seasonal keyframes
        let s = t * t * (3.0 - 2.0 * t);

        const KEYS: [Vec3; 4] = [
            Vec3::new(0.45, 0.78, 0.35), // Mid Spring
            Vec3::new(0.40, 0.72, 0.30), // Mid Summer
            Vec3::new(0.84, 0.56, 0.22), // Mid Autumn
            Vec3::new(0.48, 0.56, 0.46), // Mid Winter
        ];
        KEYS[seg].lerp(KEYS[(seg + 1) % 4], s)
    }

    /// Returns a normalized winter frost coverage factor in `[0.0, 1.0]`.
    ///
    /// Peaks at `1.0` in Mid Winter (`0.875`) and smoothly returns to `0.0` outside winter.
    #[inline]
    pub fn winter_frost_factor(&self, hour_of_day: f32) -> f32 {
        let frac = self.year_fraction(hour_of_day);
        let w = ((frac - 0.875) * TAU).cos();
        let x = ((w - 0.25) / 0.75).clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    }
}

/// Thermodynamic surface phase-change outcome for a single voxel cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IcePhaseAction {
    None,
    Freeze,
    Thaw,
}

/// Evaluates whether a voxel cell should freeze into `BlockType::Ice` or thaw back to water.
///
/// - **Freeze**: ambient temperature `< 0.0 °C`, exposed to open sky (`sky_light >= 12`),
///   not warmed by a torch (`block_light < 10`), cell is air containing a calm water source
///   (`fluid_raw & 0x80 != 0`), with open air directly above.
/// - **Thaw**: cell is `BlockType::Ice` and either ambient temperature `> 1.5 °C` or a nearby
///   heat source warms it (`block_light >= 10`).
#[inline]
pub fn evaluate_ice_phase(
    temp_c: f32,
    sky_light: u8,
    block_light: u8,
    block: BlockType,
    fluid_raw: u8,
    block_above: BlockType,
) -> IcePhaseAction {
    if block == BlockType::Ice {
        if temp_c > 1.5 || block_light >= 10 {
            return IcePhaseAction::Thaw;
        }
        return IcePhaseAction::None;
    }

    let is_water_source = (fluid_raw & 0x80) != 0 && (fluid_raw & 0x0F) >= crate::config::MAX_FLUID_LEVEL;
    if temp_c < 0.0
        && sky_light >= 12
        && block_light < 10
        && block == BlockType::Air
        && is_water_source
        && block_above == BlockType::Air
    {
        return IcePhaseAction::Freeze;
    }

    IcePhaseAction::None
}

/// Throttling timer and deterministic LCG cursor for gradual freeze/thaw updates around the player.
#[derive(Resource)]
pub struct IcePhaseTimer {
    pub timer: Timer,
    pub rng_state: u32,
}

impl Default for IcePhaseTimer {
    fn default() -> Self {
        Self {
            timer: Timer::from_seconds(0.5, TimerMode::Repeating),
            rng_state: 0x51A7_1CE5,
        }
    }
}

impl IcePhaseTimer {
    #[inline]
    fn next_i32(&mut self, half_range: i32) -> i32 {
        self.rng_state = self.rng_state.wrapping_mul(1664525).wrapping_add(1013904223);
        let span = (half_range * 2 + 1) as u32;
        ((self.rng_state >> 8) % span) as i32 - half_range
    }
}

/// Gradually freezes calm open-sky water in sub-zero weather and thaws ice in warm seasons/torchlight.
///
/// Throttled to 24 sampled surface columns every 0.5 seconds within 48m of the player to avoid
/// mass-remesh frame spikes.
pub fn seasonal_ice_phase_system(
    mut commands: Commands,
    time: Res<Time>,
    mut phase_timer: ResMut<IcePhaseTimer>,
    calendar: Res<GameCalendar>,
    cycle: Res<DayNightCycle>,
    mut world: ResMut<WorldManager>,
    q_player: Query<&Transform, With<crate::player::Player>>,
) {
    if !phase_timer.timer.tick(time.delta()).just_finished() {
        return;
    }
    let Ok(player_tf) = q_player.get_single() else { return; };

    let px = player_tf.translation.x.floor() as i32;
    let pz = player_tf.translation.z.floor() as i32;
    let season_offset = calendar.temperature_offset_c(cycle.time);

    const SAMPLES_PER_TICK: usize = 24;
    const RADIUS_BLOCKS: i32 = 48;

    for _ in 0..SAMPLES_PER_TICK {
        let gx = px + phase_timer.next_i32(RADIUS_BLOCKS);
        let gz = pz + phase_timer.next_i32(RADIUS_BLOCKS);
        let pos = IVec3::new(gx, SEA_LEVEL, gz);

        let (chunk_pos, _) = WorldManager::global_to_chunk_pos(pos);
        if !world.chunks.contains_key(&chunk_pos) {
            continue;
        }

        let block = world.get_block_global(pos);
        let fluid_raw = world.get_fluid_global(pos);
        if block != BlockType::Ice && fluid_raw == 0 {
            continue;
        }

        let above_pos = pos + IVec3::Y;
        let block_above = world.get_block_global(above_pos);
        let sky_light = world.get_sky_light_global(above_pos);
        let block_light = world.get_block_light_global(above_pos).max(world.get_block_light_global(pos));
        let climate = world.sample_climate_seasonal(pos, season_offset);

        match evaluate_ice_phase(climate.temp_c, sky_light, block_light, block, fluid_raw, block_above) {
            IcePhaseAction::Freeze => {
                world.set_fluid_global(pos, 0);
                world.set_block_global(pos, BlockType::Ice, &mut commands);
            }
            IcePhaseAction::Thaw => {
                world.set_block_global(pos, BlockType::Air, &mut commands);
                world.set_fluid_global(pos, crate::config::MAX_FLUID_LEVEL | 0x80);
                crate::world::fluid::wake_up_fluids_in_radius(&mut world, pos);
            }
            IcePhaseAction::None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_calendar_season_cycle_and_year_rollover() {
        let mut cal = GameCalendar {
            year: 1,
            day_of_year: 0,
            days_per_year: DAYS_PER_YEAR,
        };
        assert_eq!(cal.season(), Season::Spring);
        assert_eq!(cal.month(), 1);
        assert_eq!(cal.day_of_month(), 1);

        cal.advance_days(12);
        assert_eq!(cal.season(), Season::Summer);
        assert_eq!(cal.month(), 4);

        cal.advance_days(12);
        assert_eq!(cal.season(), Season::Autumn);
        assert_eq!(cal.month(), 7);

        cal.advance_days(12);
        assert_eq!(cal.season(), Season::Winter);
        assert_eq!(cal.month(), 10);

        cal.advance_days(12);
        assert_eq!(cal.year, 2);
        assert_eq!(cal.day_of_year, 0);
        assert_eq!(cal.season(), Season::Spring);
    }

    #[test]
    fn test_seasonal_temperature_and_foliage_extrema() {
        let spring = GameCalendar { year: 1, day_of_year: 6, days_per_year: 48 };
        let summer = GameCalendar { year: 1, day_of_year: 18, days_per_year: 48 };
        let autumn = GameCalendar { year: 1, day_of_year: 30, days_per_year: 48 };
        let winter = GameCalendar { year: 1, day_of_year: 42, days_per_year: 48 };

        assert!(spring.temperature_offset_c(0.0).abs() < 0.05, "Mid Spring offset should be ~0°C");
        assert!((summer.temperature_offset_c(0.0) - 12.0).abs() < 0.05, "Mid Summer peak should be +12°C");
        assert!(autumn.temperature_offset_c(0.0).abs() < 0.05, "Mid Autumn offset should be ~0°C");
        assert!((winter.temperature_offset_c(0.0) - (-18.0)).abs() < 0.05, "Mid Winter trough should be -18°C");

        // Autumn foliage should shift warm (red > green > blue)
        let autumn_tint = autumn.foliage_tint(0.0);
        assert!(autumn_tint.x > autumn_tint.y && autumn_tint.y > autumn_tint.z);
        // Winter frost factor peaks in winter and is 0 in summer
        assert!(winter.winter_frost_factor(0.0) > 0.95);
        assert_eq!(summer.winter_frost_factor(0.0), 0.0);
    }

    #[test]
    fn test_ice_phase_freeze_and_thaw_rules() {
        let water_src = crate::config::MAX_FLUID_LEVEL | 0x80;

        // Sub-zero open-sky calm water freezes
        assert_eq!(
            evaluate_ice_phase(-5.0, 15, 0, BlockType::Air, water_src, BlockType::Air),
            IcePhaseAction::Freeze
        );
        // Torch heat prevents freezing
        assert_eq!(
            evaluate_ice_phase(-5.0, 15, 12, BlockType::Air, water_src, BlockType::Air),
            IcePhaseAction::None
        );
        // Underground water (no sky exposure) does not freeze
        assert_eq!(
            evaluate_ice_phase(-5.0, 2, 0, BlockType::Air, water_src, BlockType::Air),
            IcePhaseAction::None
        );
        // Warm spring temperature thaws ice
        assert_eq!(
            evaluate_ice_phase(4.0, 15, 0, BlockType::Ice, 0, BlockType::Air),
            IcePhaseAction::Thaw
        );
        // Torch thaws ice even in freezing winter
        assert_eq!(
            evaluate_ice_phase(-12.0, 15, 11, BlockType::Ice, 0, BlockType::Air),
            IcePhaseAction::Thaw
        );
        // Sub-zero ice without heat stays frozen
        assert_eq!(
            evaluate_ice_phase(-8.0, 15, 0, BlockType::Ice, 0, BlockType::Air),
            IcePhaseAction::None
        );
    }
}
