//! Dual-axis Whittaker climate model and core biome classification.
//!
//! Provides a single deterministic source of truth shared across near-range voxel
//! terrain generation (`generator.rs`), 2.0 km stepped LOD rendering (`lod.rs`),
//! player physiological vitals (`vitals.rs`), and the F3 debug overlay (`debug.rs`).

use crate::world::generator::{NoiseModule, SEA_LEVEL};

/// Horizontal spatial frequency for the sea-level temperature field.
pub const TEMP_NOISE_SCALE: f64 = 0.00035;
/// Horizontal spatial frequency for the annual rainfall/moisture field.
pub const RAIN_NOISE_SCALE: f64 = 0.00040;
/// Domain offset separating temperature from continentality and rainfall fields.
const TEMP_OFFSET_X: f64 = 4123.7;
const TEMP_OFFSET_Z: f64 = -7891.3;
/// Domain offset separating rainfall from continentality and temperature fields.
const RAIN_OFFSET_X: f64 = -9317.1;
const RAIN_OFFSET_Z: f64 = 5231.9;

/// Elevation temperature lapse rate in °C per block above `SEA_LEVEL` (7.5 °C / 100 blocks).
pub const ELEVATION_LAPSE_RATE: f32 = 0.075;
/// Temperature threshold (°C) below which precipitation and surface cover freeze into snow.
pub const SNOWLINE_TEMP_C: f32 = 0.0;

/// Core terrestrial biomes classified via the Whittaker (temperature × rainfall) matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Biome {
    /// Hot and arid dunes underlain by sandstone; no trees.
    Desert,
    /// Mild/warm grassland with sparse oak groves.
    Plains,
    /// Temperate woodland with dense oak canopy.
    TemperateForest,
    /// Warm, saturated wetlands rich in mud and shoreline clay beds.
    Swamp,
    /// Cold boreal spruce forests transitioning into alpine snow peaks above the snowline.
    SnowyTaiga,
}

impl Biome {
    /// Returns a human-readable English display name for HUD and debug readouts.
    #[inline(always)]
    pub fn display_name(self) -> &'static str {
        match self {
            Biome::Desert => "Desert",
            Biome::Plains => "Plains",
            Biome::TemperateForest => "Temperate Forest",
            Biome::Swamp => "Swamp",
            Biome::SnowyTaiga => "Snowy Taiga",
        }
    }

    /// Returns per-mille (0..1000) tree spawn density for 1m voxel terrain generation.
    #[inline(always)]
    pub fn tree_chance_per_mille(self) -> u32 {
        match self {
            Biome::Desert => 0,
            Biome::Plains => 4,
            Biome::TemperateForest => 24,
            Biome::Swamp => 14,
            Biome::SnowyTaiga => 18,
        }
    }

    /// Returns per-mille (0..1000) canopy marker density for 8m LOD micro-voxel columns.
    #[inline(always)]
    pub fn lod_tree_chance_per_mille(self) -> u32 {
        match self {
            Biome::Desert => 0,
            Biome::Plains => 8,
            Biome::TemperateForest => 45,
            Biome::Swamp => 24,
            Biome::SnowyTaiga => 34,
        }
    }

    /// Returns `true` if this biome grows boreal spruce conifers instead of oak trees.
    #[inline(always)]
    pub fn uses_spruce_trees(self) -> bool {
        matches!(self, Biome::SnowyTaiga)
    }
}

/// Deterministic climate readout at a 3D world coordinate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClimateSample {
    /// Sea-level baseline temperature in °C before elevation lapse-rate cooling.
    pub base_temp_c: f32,
    /// Elevation-adjusted local ambient temperature in °C.
    pub temp_c: f32,
    /// Normalized annual rainfall/moisture index in `[0.0, 1.0]`.
    pub rainfall: f32,
    /// Whittaker biome derived from `(temp_c, rainfall)`.
    pub biome: Biome,
}

/// Classifies a terrestrial biome from elevation-adjusted temperature (°C) and rainfall (`0..=1`).
#[inline]
pub fn classify_biome(temp_c: f32, rainfall: f32) -> Biome {
    if temp_c < 2.0 {
        Biome::SnowyTaiga
    } else if temp_c >= 20.0 && rainfall < 0.34 {
        Biome::Desert
    } else if temp_c >= 12.0 && rainfall >= 0.68 {
        Biome::Swamp
    } else if rainfall >= 0.45 {
        Biome::TemperateForest
    } else {
        Biome::Plains
    }
}

/// Samples deterministic dual-axis climate `(base_temp_c, temp_c, rainfall, biome)` at `(gx, gy, gz)`
/// using the annual baseline (`season_temp_offset_c = 0.0`).
///
/// Terrain and static LOD generation call this so world geometry remains deterministic across seasons.
#[inline]
pub fn sample_climate<N: NoiseModule>(noise: &N, gx: i32, gy: i32, gz: i32) -> ClimateSample {
    sample_climate_with_season(noise, gx, gy, gz, 0.0)
}

/// Samples dual-axis climate at `(gx, gy, gz)` with an added seasonal temperature offset (°C).
///
/// The static `biome` classification remains anchored to the annual baseline temperature so
/// terrestrial ecosystems do not instantaneously mutate into deserts or taigas each season,
/// while `temp_c` reflects live seasonal warmth/chill for physiology, weather, and ice phase changes.
#[inline]
pub fn sample_climate_with_season<N: NoiseModule>(
    noise: &N,
    gx: i32,
    gy: i32,
    gz: i32,
    season_temp_offset_c: f32,
) -> ClimateSample {
    let fx = gx as f64;
    let fz = gz as f64;

    // Raw Perlin/Fbm output typically falls within [-0.6, 0.6].
    let raw_temp = noise.sample_2d(fx * TEMP_NOISE_SCALE + TEMP_OFFSET_X, fz * TEMP_NOISE_SCALE + TEMP_OFFSET_Z);
    let raw_rain = noise.sample_2d(fx * RAIN_NOISE_SCALE + RAIN_OFFSET_X, fz * RAIN_NOISE_SCALE + RAIN_OFFSET_Z);

    // Map temperature to roughly [-8°C, 36°C] centered at 14°C (temperate baseline).
    let base_temp_c = (14.0 + (raw_temp / 0.6) * 22.0).clamp(-10.0, 38.0);
    // Map rainfall to [0.0, 1.0] centered at 0.5.
    let rainfall = (0.5 + (raw_rain / 0.6) * 0.5).clamp(0.0, 1.0);

    // Apply elevation lapse rate only above sea level.
    let elevation_above_sea = (gy - SEA_LEVEL).max(0) as f32;
    let annual_temp_c = base_temp_c - elevation_above_sea * ELEVATION_LAPSE_RATE;
    let biome = classify_biome(annual_temp_c, rainfall);
    let temp_c = annual_temp_c + season_temp_offset_c;

    ClimateSample {
        base_temp_c,
        temp_c,
        rainfall,
        biome,
    }
}

/// Computes a smooth, organically undulating alpine rockline altitude (`~492..=548`) at `(gx, gz)`.
///
/// Shared between near-range voxel generation (`generator.rs`) and stepped LOD (`lod.rs`)
/// to eliminate ruler-straight horizontal biome/stone bands across mountain ranges.
#[inline]
pub fn alpine_rockline_y(gx: i32, gz: i32) -> i32 {
    let x = gx as f32;
    let z = gz as f32;
    let wave1 = (x * 0.011 + z * 0.007).sin() * 18.0;
    let wave2 = (x * 0.029 - z * 0.023).cos() * 10.0;
    520 + (wave1 + wave2) as i32
}

/// Computes a smooth alpine snow-cap altitude (`~532..=588`) at `(gx, gz)`.
#[inline]
pub fn alpine_snow_cap_y(gx: i32, gz: i32) -> i32 {
    alpine_rockline_y(gx, gz) + 40
}

#[cfg(test)]
mod tests {
    use super::*;

    struct AxisNoise {
        temp_raw: f32,
        rain_raw: f32,
    }

    impl NoiseModule for AxisNoise {
        fn sample_2d(&self, x: f64, _z: f64) -> f32 {
            if x > 0.0 {
                self.temp_raw
            } else {
                self.rain_raw
            }
        }
        fn sample_3d(&self, _x: f64, _y: f64, _z: f64) -> f32 {
            0.0
        }
    }

    #[test]
    fn test_whittaker_biome_classification_all_five() {
        assert_eq!(classify_biome(30.0, 0.15), Biome::Desert);
        assert_eq!(classify_biome(18.0, 0.30), Biome::Plains);
        assert_eq!(classify_biome(15.0, 0.55), Biome::TemperateForest);
        assert_eq!(classify_biome(22.0, 0.80), Biome::Swamp);
        assert_eq!(classify_biome(-4.0, 0.50), Biome::SnowyTaiga);
    }

    #[test]
    fn test_elevation_lapse_rate_cools_high_peaks_into_snowy_taiga() {
        let warm_noise = AxisNoise { temp_raw: 0.3, rain_raw: 0.1 }; // ~25°C, rain ~0.58
        let sea_level_climate = sample_climate(&warm_noise, 0, SEA_LEVEL, 0);
        let alpine_climate = sample_climate(&warm_noise, 0, 620, 0);

        assert_eq!(sea_level_climate.biome, Biome::TemperateForest);
        assert!(
            alpine_climate.temp_c < SNOWLINE_TEMP_C,
            "High alpine peak must cool below freezing: {}",
            alpine_climate.temp_c
        );
        assert_eq!(alpine_climate.biome, Biome::SnowyTaiga);
    }

    #[test]
    fn test_desert_has_no_trees_and_forest_denser_than_plains() {
        assert_eq!(Biome::Desert.tree_chance_per_mille(), 0);
        assert_eq!(Biome::Desert.lod_tree_chance_per_mille(), 0);
        assert!(Biome::TemperateForest.tree_chance_per_mille() > Biome::Plains.tree_chance_per_mille());
        assert!(Biome::SnowyTaiga.uses_spruce_trees());
        assert!(!Biome::TemperateForest.uses_spruce_trees());
    }
}
