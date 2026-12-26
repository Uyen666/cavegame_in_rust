//! Dynamic weather state machine, local climate-aware precipitation conversion,
//! and atmospheric transition parameters (MOD.md Layer 3).

use bevy::prelude::*;
use crate::world::calendar::{GameCalendar, Season};

/// Global atmospheric weather regimes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WeatherType {
    /// Bright sun, scattered fair-weather clouds, maximum visibility.
    Clear,
    /// Thickening cloud cover and subdued skylight without precipitation.
    Overcast,
    /// Steady rainfall (converts to snow below 0°C, overcast in arid deserts).
    Rain,
    /// Heavy storm with dark cloud deck, reduced visibility, wind-driven rain, and lightning flashes.
    Thunderstorm,
    /// Cold snowfall regime (converts to rain in warm lowland climates).
    Snow,
}

impl WeatherType {
    /// Returns a human-readable English display name for HUD and F3 readouts.
    #[inline(always)]
    pub fn display_name(self) -> &'static str {
        match self {
            WeatherType::Clear => "Clear",
            WeatherType::Overcast => "Overcast",
            WeatherType::Rain => "Rain",
            WeatherType::Thunderstorm => "Thunderstorm",
            WeatherType::Snow => "Snow",
        }
    }

    /// Advances to the next weather preset (used by F3 debug controls).
    #[inline(always)]
    pub fn next_cycle(self) -> Self {
        match self {
            WeatherType::Clear => WeatherType::Overcast,
            WeatherType::Overcast => WeatherType::Rain,
            WeatherType::Rain => WeatherType::Thunderstorm,
            WeatherType::Thunderstorm => WeatherType::Snow,
            WeatherType::Snow => WeatherType::Clear,
        }
    }

    /// Returns `true` if this weather produces active falling precipitation.
    #[inline(always)]
    pub fn is_precipitating(self) -> bool {
        matches!(self, WeatherType::Rain | WeatherType::Thunderstorm | WeatherType::Snow)
    }

    /// Target cloud deck coverage in `[0.0, 1.0]` for `sky.wgsl`.
    #[inline(always)]
    pub fn target_cloud_coverage(self) -> f32 {
        match self {
            WeatherType::Clear => 0.24,
            WeatherType::Overcast => 0.78,
            WeatherType::Rain => 0.90,
            WeatherType::Snow => 0.88,
            WeatherType::Thunderstorm => 1.0,
        }
    }

    /// Target ambient skylight attenuation in `[0.0, 1.0]` (fraction of daylight dimmed).
    #[inline(always)]
    pub fn target_sky_dimming(self) -> f32 {
        match self {
            WeatherType::Clear => 0.0,
            WeatherType::Overcast => 0.20,
            WeatherType::Rain => 0.34,
            WeatherType::Snow => 0.26,
            WeatherType::Thunderstorm => 0.50,
        }
    }

    /// Target precipitation intensity in `[0.0, 1.0]`.
    #[inline(always)]
    pub fn target_intensity(self) -> f32 {
        match self {
            WeatherType::Clear | WeatherType::Overcast => 0.0,
            WeatherType::Rain => 0.75,
            WeatherType::Snow => 0.70,
            WeatherType::Thunderstorm => 1.0,
        }
    }

    /// Target atmospheric fog end distance in meters (blended smoothly in `update_fog_color`).
    #[inline(always)]
    pub fn target_fog_end(self) -> f32 {
        match self {
            WeatherType::Clear => crate::render::lod::LOD_FOG_END,
            WeatherType::Overcast => 3200.0,
            WeatherType::Rain => 1650.0,
            WeatherType::Snow => 1250.0,
            WeatherType::Thunderstorm => 950.0,
        }
    }
}

/// Global weather scheduler resource driving smooth transitions, wind, and lightning.
#[derive(Resource, Debug, Clone)]
pub struct WeatherState {
    /// Currently active weather regime.
    pub current: WeatherType,
    /// Target weather regime being interpolated toward.
    pub target: WeatherType,
    /// Smoothed precipitation intensity in `[0.0, 1.0]`.
    pub intensity: f32,
    /// Smoothed sky cloud coverage in `[0.0, 1.0]`.
    pub cloud_coverage: f32,
    /// Smoothed daylight attenuation in `[0.0, 0.6]`.
    pub sky_dimming: f32,
    /// Instantaneous lightning flash illumination in `[0.0, 1.0]`.
    pub lightning_flash: f32,
    /// Horizontal wind direction vector for drifting rain and snow.
    pub wind_dir: Vec2,
    /// Seconds remaining until the next weather regime roll.
    pub time_until_change: f32,
    /// Cooldown in seconds before the next possible thunderstorm flash.
    pub lightning_cooldown: f32,
    /// Deterministic LCG state for weather transitions and lightning timing.
    pub rng_state: u32,
}

impl Default for WeatherState {
    fn default() -> Self {
        Self {
            current: WeatherType::Clear,
            target: WeatherType::Clear,
            intensity: 0.0,
            cloud_coverage: WeatherType::Clear.target_cloud_coverage(),
            sky_dimming: 0.0,
            lightning_flash: 0.0,
            wind_dir: Vec2::new(0.85, 0.52).normalize(),
            time_until_change: 150.0,
            lightning_cooldown: 6.0,
            rng_state: 0xC01D_5704,
        }
    }
}

impl WeatherState {
    #[inline]
    fn next_f32(&mut self) -> f32 {
        self.rng_state = self.rng_state.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.rng_state as f32) / (u32::MAX as f32)
    }

    /// Immediately switches to `weather` and snaps transition parameters (used by debug controls).
    pub fn force_weather(&mut self, weather: WeatherType) {
        self.current = weather;
        self.target = weather;
        self.intensity = weather.target_intensity();
        self.cloud_coverage = weather.target_cloud_coverage();
        self.sky_dimming = weather.target_sky_dimming();
        self.lightning_flash = if weather == WeatherType::Thunderstorm { 0.85 } else { 0.0 };
        self.time_until_change = 180.0;
    }

    /// Computes effective daylight sky factor combining `DayNightCycle::sky_factor`,
    /// storm cloud dimming, and momentary lightning illumination.
    #[inline]
    pub fn effective_sky_factor(&self, base_sky_factor: f32) -> f32 {
        let dimmed = (base_sky_factor * (1.0 - self.sky_dimming)).max(0.05);
        (dimmed + self.lightning_flash * 0.45).min(1.0)
    }
}

/// Resolves the local weather experienced at a world position based on local seasonal temperature
/// and biome rainfall.
///
/// - Arid deserts (`rainfall < 0.24` and `temp_c > 18.0`) suppress rainfall into dry `Overcast`.
/// - Sub-zero temperatures (`temp_c < 0.0`) automatically turn `Rain`/`Thunderstorm` into `Snow`.
/// - Warm climates (`temp_c >= 2.0`) melt global `Snow` back into `Rain`.
#[inline]
pub fn effective_weather_at(global: WeatherType, temp_c: f32, rainfall: f32) -> WeatherType {
    match global {
        WeatherType::Clear => WeatherType::Clear,
        WeatherType::Overcast => WeatherType::Overcast,
        WeatherType::Rain | WeatherType::Thunderstorm => {
            if temp_c < 0.0 {
                WeatherType::Snow
            } else if rainfall < 0.24 && temp_c > 18.0 {
                WeatherType::Overcast
            } else {
                global
            }
        }
        WeatherType::Snow => {
            if temp_c >= 2.0 {
                if rainfall < 0.24 && temp_c > 18.0 {
                    WeatherType::Overcast
                } else {
                    WeatherType::Rain
                }
            } else {
                WeatherType::Snow
            }
        }
    }
}

/// Computes per-second wetness accumulation from local weather when the player is outdoors.
#[inline]
pub fn compute_weather_wetness_rate(
    local_weather: WeatherType,
    intensity: f32,
    is_exposed_to_sky: bool,
) -> f32 {
    if !is_exposed_to_sky || intensity <= 0.05 {
        return 0.0;
    }
    match local_weather {
        WeatherType::Rain => 0.14 * intensity,
        WeatherType::Thunderstorm => 0.26 * intensity,
        WeatherType::Snow => 0.08 * intensity,
        WeatherType::Clear | WeatherType::Overcast => 0.0,
    }
}

/// Selects the next global weather regime given the active astronomical `season` and a `[0, 1)` roll.
#[inline]
pub fn roll_next_weather(season: Season, roll: f32) -> WeatherType {
    let r = roll.clamp(0.0, 0.9999);
    match season {
        Season::Spring => {
            if r < 0.38 {
                WeatherType::Clear
            } else if r < 0.62 {
                WeatherType::Overcast
            } else if r < 0.90 {
                WeatherType::Rain
            } else {
                WeatherType::Thunderstorm
            }
        }
        Season::Summer => {
            if r < 0.56 {
                WeatherType::Clear
            } else if r < 0.74 {
                WeatherType::Overcast
            } else if r < 0.86 {
                WeatherType::Rain
            } else {
                WeatherType::Thunderstorm
            }
        }
        Season::Autumn => {
            if r < 0.30 {
                WeatherType::Clear
            } else if r < 0.60 {
                WeatherType::Overcast
            } else if r < 0.92 {
                WeatherType::Rain
            } else {
                WeatherType::Thunderstorm
            }
        }
        Season::Winter => {
            if r < 0.28 {
                WeatherType::Clear
            } else if r < 0.55 {
                WeatherType::Overcast
            } else {
                WeatherType::Snow
            }
        }
    }
}

/// Advances the global weather state machine, smooth transitions, and thunderstorm flashes.
pub fn update_weather_system(
    time: Res<Time>,
    calendar: Res<GameCalendar>,
    mut weather: ResMut<WeatherState>,
) {
    let dt = time.delta_seconds().min(0.1);
    if dt <= 0.0 {
        return;
    }

    weather.time_until_change -= dt;
    if weather.time_until_change <= 0.0 {
        let roll = weather.next_f32();
        let next = roll_next_weather(calendar.season(), roll);
        weather.target = next;
        // Weather persists for 90..210 real seconds before rolling again
        weather.time_until_change = 90.0 + weather.next_f32() * 120.0;
        let wind_angle = weather.next_f32() * std::f32::consts::TAU;
        weather.wind_dir = Vec2::new(wind_angle.cos(), wind_angle.sin());
    }

    // Smoothly interpolate atmospheric parameters (~10s transition)
    let blend = (dt * 0.14).clamp(0.0, 1.0);
    let target_intensity = weather.target.target_intensity();
    let target_clouds = weather.target.target_cloud_coverage();
    let target_dim = weather.target.target_sky_dimming();

    weather.intensity += (target_intensity - weather.intensity) * blend;
    weather.cloud_coverage += (target_clouds - weather.cloud_coverage) * blend;
    weather.sky_dimming += (target_dim - weather.sky_dimming) * blend;

    if weather.current != weather.target {
        if weather.target.is_precipitating() && weather.cloud_coverage > 0.65 {
            weather.current = weather.target;
        } else if !weather.target.is_precipitating() && weather.intensity < 0.12 {
            weather.current = weather.target;
        }
    }

    // Decay lightning flash rapidly, trigger periodic flashes during active thunderstorms
    weather.lightning_flash = (weather.lightning_flash - dt * 3.8).max(0.0);
    if weather.current == WeatherType::Thunderstorm && weather.intensity > 0.65 {
        weather.lightning_cooldown -= dt;
        if weather.lightning_cooldown <= 0.0 {
            weather.lightning_flash = 0.75 + weather.next_f32() * 0.25;
            weather.lightning_cooldown = 4.5 + weather.next_f32() * 11.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_effective_weather_converts_rain_to_snow_below_freezing_and_suppresses_in_desert() {
        assert_eq!(effective_weather_at(WeatherType::Rain, -3.0, 0.55), WeatherType::Snow);
        assert_eq!(effective_weather_at(WeatherType::Thunderstorm, -1.5, 0.60), WeatherType::Snow);
        assert_eq!(effective_weather_at(WeatherType::Rain, 32.0, 0.12), WeatherType::Overcast);
        assert_eq!(effective_weather_at(WeatherType::Snow, 14.0, 0.50), WeatherType::Rain);
        assert_eq!(effective_weather_at(WeatherType::Rain, 15.0, 0.55), WeatherType::Rain);
    }

    #[test]
    fn test_weather_wetness_respects_shelter_and_intensity() {
        assert_eq!(compute_weather_wetness_rate(WeatherType::Rain, 0.8, false), 0.0);
        assert_eq!(compute_weather_wetness_rate(WeatherType::Clear, 1.0, true), 0.0);
        let rain_rate = compute_weather_wetness_rate(WeatherType::Rain, 1.0, true);
        let storm_rate = compute_weather_wetness_rate(WeatherType::Thunderstorm, 1.0, true);
        let snow_rate = compute_weather_wetness_rate(WeatherType::Snow, 1.0, true);
        assert!(storm_rate > rain_rate && rain_rate > snow_rate && snow_rate > 0.0);
    }

    #[test]
    fn test_seasonal_weather_rolls_cover_expected_regimes() {
        assert_eq!(roll_next_weather(Season::Winter, 0.85), WeatherType::Snow);
        assert_eq!(roll_next_weather(Season::Summer, 0.10), WeatherType::Clear);
        assert_eq!(roll_next_weather(Season::Summer, 0.95), WeatherType::Thunderstorm);
        assert_eq!(roll_next_weather(Season::Autumn, 0.75), WeatherType::Rain);
    }
}
