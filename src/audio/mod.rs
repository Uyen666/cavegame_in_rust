//! Procedural PCM audio synthesizer and event-driven SFX playback (zero external audio files).
//!
//! Synthesizes crisp, material-aware sound effects for every `SoundCategory` (Grass, Dirt,
//! Stone, Wood, Gravel, Sand, Glass) plus environmental/UI events (WaterSplash, FireIgnite,
//! Thunder, DrinkWater, ClaySquish, UiClick) directly through Bevy 0.14's `Decodable` audio pipeline.

use bevy::audio::{AddAudioSource, Decodable, Source, Volume};
use bevy::prelude::*;
use std::sync::Arc;
use std::time::Duration;

use crate::config::EngineConfig;
use crate::world::registry::SoundCategory;
use crate::world::WeatherState;

const SAMPLE_RATE: u32 = 22_050;

/// Custom in-memory PCM audio asset played via Bevy's native audio mixer.
#[derive(Asset, TypePath, Clone, Debug)]
pub struct ProceduralSound {
    pub samples: Arc<[f32]>,
    pub sample_rate: u32,
}

/// Streaming decoder over a `ProceduralSound` buffer.
pub struct ProceduralDecoder {
    samples: Arc<[f32]>,
    index: usize,
    sample_rate: u32,
}

impl Iterator for ProceduralDecoder {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.index < self.samples.len() {
            let s = self.samples[self.index];
            self.index += 1;
            Some(s)
        } else {
            None
        }
    }
}

impl Source for ProceduralDecoder {
    #[inline]
    fn current_frame_len(&self) -> Option<usize> {
        Some(self.samples.len().saturating_sub(self.index))
    }

    #[inline]
    fn channels(&self) -> u16 {
        1
    }

    #[inline]
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    #[inline]
    fn total_duration(&self) -> Option<Duration> {
        Some(Duration::from_secs_f32(
            self.samples.len() as f32 / self.sample_rate.max(1) as f32,
        ))
    }
}

impl Decodable for ProceduralSound {
    type DecoderItem = f32;
    type Decoder = ProceduralDecoder;

    fn decoder(&self) -> Self::Decoder {
        ProceduralDecoder {
            samples: Arc::clone(&self.samples),
            index: 0,
            sample_rate: self.sample_rate,
        }
    }
}

/// Logical sound effects supported by the procedural audio bank.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SfxKind {
    Block(SoundCategory),
    WaterSplash,
    FireIgnite,
    Thunder,
    DrinkWater,
    ClaySquish,
    UiClick,
}

/// Event fired by gameplay, weather, and UI systems to play a one-shot sound effect.
#[derive(Event, Debug, Clone, Copy)]
pub struct PlaySfxEvent {
    pub kind: SfxKind,
    /// Relative loudness multiplier in `[0.0, 1.5]`.
    pub volume: f32,
    /// Playback pitch multiplier (e.g. `0.9..1.12` for organic variation).
    pub pitch: f32,
}

impl PlaySfxEvent {
    /// Creates a standard SFX event with default full volume and neutral pitch.
    #[inline]
    pub fn new(kind: SfxKind) -> Self {
        Self {
            kind,
            volume: 1.0,
            pitch: 1.0,
        }
    }

    /// Creates an SFX event with explicit volume and pitch scaling.
    #[inline]
    pub fn with_params(kind: SfxKind, volume: f32, pitch: f32) -> Self {
        Self { kind, volume, pitch }
    }
}

/// Pre-synthesized handles to all procedural sound assets.
#[derive(Resource)]
pub struct SoundBank {
    pub grass: Handle<ProceduralSound>,
    pub dirt: Handle<ProceduralSound>,
    pub stone: Handle<ProceduralSound>,
    pub wood: Handle<ProceduralSound>,
    pub gravel: Handle<ProceduralSound>,
    pub sand: Handle<ProceduralSound>,
    pub glass: Handle<ProceduralSound>,
    pub water_splash: Handle<ProceduralSound>,
    pub fire_ignite: Handle<ProceduralSound>,
    pub thunder: Handle<ProceduralSound>,
    pub drink_water: Handle<ProceduralSound>,
    pub clay_squish: Handle<ProceduralSound>,
    pub ui_click: Handle<ProceduralSound>,
}

impl SoundBank {
    fn get(&self, kind: SfxKind) -> Option<Handle<ProceduralSound>> {
        match kind {
            SfxKind::Block(SoundCategory::None) => None,
            SfxKind::Block(SoundCategory::Grass) => Some(self.grass.clone()),
            SfxKind::Block(SoundCategory::Dirt) => Some(self.dirt.clone()),
            SfxKind::Block(SoundCategory::Stone) => Some(self.stone.clone()),
            SfxKind::Block(SoundCategory::Wood) => Some(self.wood.clone()),
            SfxKind::Block(SoundCategory::Gravel) => Some(self.gravel.clone()),
            SfxKind::Block(SoundCategory::Sand) => Some(self.sand.clone()),
            SfxKind::Block(SoundCategory::Glass) => Some(self.glass.clone()),
            SfxKind::WaterSplash => Some(self.water_splash.clone()),
            SfxKind::FireIgnite => Some(self.fire_ignite.clone()),
            SfxKind::Thunder => Some(self.thunder.clone()),
            SfxKind::DrinkWater => Some(self.drink_water.clone()),
            SfxKind::ClaySquish => Some(self.clay_squish.clone()),
            SfxKind::UiClick => Some(self.ui_click.clone()),
        }
    }
}

/// Deterministic PRNG for noise-based synthesis.
#[inline]
fn next_noise(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    ((*seed >> 8) as f32 / (1u32 << 24) as f32) * 2.0 - 1.0
}

/// Synthesizes a normalized mono PCM buffer (`[-1.0, 1.0]`) for the requested `SfxKind`.
pub fn synthesize_sfx_samples(kind: SfxKind) -> Vec<f32> {
    let sr = SAMPLE_RATE as f32;
    let mut seed: u32 = match kind {
        SfxKind::Block(SoundCategory::Grass) => 0x101,
        SfxKind::Block(SoundCategory::Dirt) => 0x202,
        SfxKind::Block(SoundCategory::Stone) => 0x303,
        SfxKind::Block(SoundCategory::Wood) => 0x404,
        SfxKind::Block(SoundCategory::Gravel) => 0x505,
        SfxKind::Block(SoundCategory::Sand) => 0x606,
        SfxKind::Block(SoundCategory::Glass) => 0x707,
        SfxKind::WaterSplash => 0x808,
        SfxKind::FireIgnite => 0x909,
        SfxKind::Thunder => 0xA0A,
        SfxKind::DrinkWater => 0xB0B,
        SfxKind::ClaySquish => 0xC0C,
        SfxKind::UiClick => 0xD0D,
        SfxKind::Block(SoundCategory::None) => 0x001,
    };

    let duration_secs = match kind {
        SfxKind::Thunder => 1.35,
        SfxKind::WaterSplash | SfxKind::DrinkWater => 0.24,
        SfxKind::FireIgnite => 0.22,
        SfxKind::UiClick => 0.055,
        SfxKind::Block(SoundCategory::Glass) => 0.16,
        _ => 0.12,
    };

    let len = (sr * duration_secs) as usize;
    let mut out = Vec::with_capacity(len);
    let mut lp = 0.0f32;

    for i in 0..len {
        let t = i as f32 / sr;
        let u = i as f32 / len.max(1) as f32;
        let raw_n = next_noise(&mut seed);

        let sample = match kind {
            SfxKind::Block(SoundCategory::Stone) => {
                // Sharp mineral clack: resonant body + snappy high-mid transient
                let env = (-t * 36.0).exp();
                let body = (t * 210.0 * std::f32::consts::TAU).sin() * 0.45
                    + (t * 530.0 * std::f32::consts::TAU).sin() * 0.25;
                lp += (raw_n - lp) * 0.35;
                (body + lp * 0.55) * env * 0.65
            }
            SfxKind::Block(SoundCategory::Wood) => {
                // Hollow wooden knock
                let env = (-t * 28.0).exp();
                let f = 185.0 - 45.0 * u;
                let knock = (t * f * std::f32::consts::TAU).sin() * 0.65
                    + (t * f * 2.4 * std::f32::consts::TAU).sin() * 0.22;
                lp += (raw_n - lp) * 0.18;
                (knock + lp * 0.22) * env * 0.65
            }
            SfxKind::Block(SoundCategory::Grass) => {
                // Crisp leafy rustle
                let env = (u * std::f32::consts::PI).sin() * (-t * 14.0).exp();
                lp += (raw_n - lp) * 0.45;
                let hp = raw_n - lp * 0.6;
                hp * env * 0.38
            }
            SfxKind::Block(SoundCategory::Dirt) => {
                // Soft earthy thud
                let env = (-t * 24.0).exp();
                lp += (raw_n - lp) * 0.16;
                let thud = (t * (110.0 - 35.0 * u) * std::f32::consts::TAU).sin() * 0.55;
                (thud + lp * 0.55) * env * 0.58
            }
            SfxKind::Block(SoundCategory::Gravel) => {
                // Crunchy multi-grain clatter
                let env = (-t * 20.0).exp();
                let pulse = (t * 75.0 * std::f32::consts::TAU).sin().abs();
                lp += (raw_n - lp) * 0.40;
                (lp * 0.7 + raw_n * 0.35) * (0.45 + 0.55 * pulse) * env * 0.55
            }
            SfxKind::Block(SoundCategory::Sand) => {
                // Fine grainy brush
                let env = (u * std::f32::consts::PI).sin() * (-t * 12.0).exp();
                lp += (raw_n - lp) * 0.55;
                (raw_n - lp * 0.4) * env * 0.36
            }
            SfxKind::Block(SoundCategory::Glass) => {
                // Crystalline glass/ice chime
                let env = (-t * 22.0).exp();
                let chime = (t * 1480.0 * std::f32::consts::TAU).sin() * 0.38
                    + (t * 2310.0 * std::f32::consts::TAU).sin() * 0.28
                    + (t * 3620.0 * std::f32::consts::TAU).sin() * 0.18;
                (chime + raw_n * 0.18 * (-t * 60.0).exp()) * env * 0.55
            }
            SfxKind::WaterSplash => {
                // Bubbly splash burst
                let env = (u * std::f32::consts::PI).sin().powf(0.6) * (-t * 8.0).exp();
                lp += (raw_n - lp) * 0.22;
                let bubble = (t * (320.0 + 280.0 * u) * std::f32::consts::TAU).sin() * 0.25;
                (lp * 0.85 + bubble) * env * 0.55
            }
            SfxKind::DrinkWater => {
                // Double gulp upward pitch sweep
                let env = (u * std::f32::consts::PI).sin() * (0.6 + 0.4 * (u * 2.0 * std::f32::consts::TAU).sin().abs());
                let freq = 220.0 + 260.0 * (u * 2.0).fract();
                let tone = (t * freq * std::f32::consts::TAU).sin() * 0.45;
                lp += (raw_n - lp) * 0.18;
                (tone + lp * 0.3) * env * 0.52
            }
            SfxKind::FireIgnite => {
                // Flint strike + warm whoosh ignition
                let spark = raw_n * (-t * 55.0).exp() * 0.65;
                let whoosh_env = (u * std::f32::consts::PI).sin() * (-t * 7.0).exp();
                lp += (raw_n - lp) * 0.14;
                (spark + lp * whoosh_env * 0.85) * 0.60
            }
            SfxKind::Thunder => {
                // Deep rolling sub-bass thunder clap
                let attack = (t * 14.0).min(1.0);
                let decay = (-t * 2.2).exp();
                let rumble_mod = 0.65 + 0.35 * (t * 5.3 * std::f32::consts::TAU).sin();
                lp += (raw_n - lp) * 0.045;
                let sub = (t * (54.0 - 18.0 * u) * std::f32::consts::TAU).sin() * 0.32;
                (lp * 1.65 + sub) * attack * decay * rumble_mod * 0.72
            }
            SfxKind::ClaySquish => {
                // Soft wet clay squelch
                let env = (-t * 20.0).exp();
                let freq = 260.0 - 120.0 * u;
                lp += (raw_n - lp) * 0.20;
                ((t * freq * std::f32::consts::TAU).sin() * 0.45 + lp * 0.45) * env * 0.50
            }
            SfxKind::UiClick => {
                // Clean tactile UI tick
                let env = (-t * 65.0).exp();
                let tick = (t * 880.0 * std::f32::consts::TAU).sin() * 0.55
                    + (t * 1320.0 * std::f32::consts::TAU).sin() * 0.25;
                tick * env * 0.42
            }
            SfxKind::Block(SoundCategory::None) => 0.0,
        };

        out.push(sample.clamp(-1.0, 1.0));
    }

    out
}

/// Plugin registering procedural audio assets, SFX event dispatch, and weather thunder audio.
pub struct GameAudioPlugin;

impl Plugin for GameAudioPlugin {
    fn build(&self, app: &mut App) {
        app.add_audio_source::<ProceduralSound>()
            .add_event::<PlaySfxEvent>()
            .add_systems(Startup, setup_sound_bank)
            .add_systems(Update, (handle_play_sfx_events, trigger_thunder_sfx));
    }
}

fn setup_sound_bank(mut commands: Commands, mut sounds: ResMut<Assets<ProceduralSound>>) {
    let mut make = |kind: SfxKind| {
        sounds.add(ProceduralSound {
            samples: Arc::from(synthesize_sfx_samples(kind)),
            sample_rate: SAMPLE_RATE,
        })
    };

    commands.insert_resource(SoundBank {
        grass: make(SfxKind::Block(SoundCategory::Grass)),
        dirt: make(SfxKind::Block(SoundCategory::Dirt)),
        stone: make(SfxKind::Block(SoundCategory::Stone)),
        wood: make(SfxKind::Block(SoundCategory::Wood)),
        gravel: make(SfxKind::Block(SoundCategory::Gravel)),
        sand: make(SfxKind::Block(SoundCategory::Sand)),
        glass: make(SfxKind::Block(SoundCategory::Glass)),
        water_splash: make(SfxKind::WaterSplash),
        fire_ignite: make(SfxKind::FireIgnite),
        thunder: make(SfxKind::Thunder),
        drink_water: make(SfxKind::DrinkWater),
        clay_squish: make(SfxKind::ClaySquish),
        ui_click: make(SfxKind::UiClick),
    });
}

fn handle_play_sfx_events(
    mut commands: Commands,
    mut events: EventReader<PlaySfxEvent>,
    bank: Option<Res<SoundBank>>,
    config: Res<EngineConfig>,
) {
    let Some(bank) = bank else { return; };
    if config.master_volume <= 0.001 {
        events.clear();
        return;
    }

    for ev in events.read() {
        let Some(handle) = bank.get(ev.kind) else { continue; };
        let vol = (ev.volume * config.master_volume).clamp(0.0, 1.0);
        if vol <= 0.001 {
            continue;
        }
        commands.spawn(AudioSourceBundle::<ProceduralSound> {
            source: handle,
            settings: PlaybackSettings::DESPAWN
                .with_volume(Volume::new(vol))
                .with_speed(ev.pitch.clamp(0.5, 1.8)),
        });
    }
}

fn trigger_thunder_sfx(
    weather: Res<WeatherState>,
    mut prev_flash: Local<f32>,
    mut sfx: EventWriter<PlaySfxEvent>,
) {
    // Detect sharp upward lightning flash spike to play rolling thunder
    if weather.lightning_flash > 0.55 && *prev_flash <= 0.55 {
        sfx.send(PlaySfxEvent::with_params(SfxKind::Thunder, 0.9, 0.92));
    }
    *prev_flash = weather.lightning_flash;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_all_procedural_sfx_synthesize_valid_bounded_pcm() {
        let kinds = [
            SfxKind::Block(SoundCategory::Grass),
            SfxKind::Block(SoundCategory::Dirt),
            SfxKind::Block(SoundCategory::Stone),
            SfxKind::Block(SoundCategory::Wood),
            SfxKind::Block(SoundCategory::Gravel),
            SfxKind::Block(SoundCategory::Sand),
            SfxKind::Block(SoundCategory::Glass),
            SfxKind::WaterSplash,
            SfxKind::FireIgnite,
            SfxKind::Thunder,
            SfxKind::DrinkWater,
            SfxKind::ClaySquish,
            SfxKind::UiClick,
        ];

        for kind in kinds {
            let samples = synthesize_sfx_samples(kind);
            assert!(!samples.is_empty(), "{:?} must produce non-empty PCM buffer", kind);
            let mut max_abs = 0.0f32;
            for &s in &samples {
                assert!(s.is_finite() && (-1.0..=1.0).contains(&s), "{:?} sample out of range: {}", kind, s);
                max_abs = max_abs.max(s.abs());
            }
            assert!(max_abs > 0.05, "{:?} must be audible (peak = {})", kind, max_abs);
        }
    }
}
