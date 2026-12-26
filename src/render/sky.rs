//! Procedural atmospheric sky dome with Rayleigh gradient, sun disk, drifting clouds, and stars.
#![allow(dead_code)]

use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, Face, ShaderRef, ShaderType};
use bevy::render::view::NoFrustumCulling;

/// GPU uniform block driving `assets/shaders/sky.wgsl`.
#[allow(dead_code)]
#[derive(Clone, Default, ShaderType, Debug)]
pub struct SkyUniform {
    pub sun_dir: Vec4,
    pub fog_color: Vec4,
    pub sky_factor: f32,
    pub cloud_coverage: f32,
    pub storm_dimming: f32,
    pub lightning_flash: f32,
}

/// Custom Bevy material rendering the inside of the atmospheric sky sphere.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct SkyMaterial {
    #[uniform(0)]
    pub uniform: SkyUniform,
}

impl Material for SkyMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/sky.wgsl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "shaders/sky.wgsl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Opaque
    }

    fn specialize(
        _pipeline: &bevy::pbr::MaterialPipeline<Self>,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        layout: &bevy::render::mesh::MeshVertexBufferLayoutRef,
        _key: bevy::pbr::MaterialPipelineKey<Self>,
    ) -> Result<(), bevy::render::render_resource::SpecializedMeshPipelineError> {
        // Render the inner shell of the sphere without writing to depth
        descriptor.primitive.cull_mode = Some(Face::Front);
        if let Some(ref mut ds) = descriptor.depth_stencil {
            ds.depth_write_enabled = false;
        }
        let vertex_layout = layout.0.get_layout(&[Mesh::ATTRIBUTE_POSITION.at_shader_location(0)])?;
        descriptor.vertex.buffers[0] = vertex_layout;
        Ok(())
    }
}

/// Marker component for the sky dome entity tracking the active camera.
#[derive(Component)]
pub struct SkyDome;

/// Plugin managing the procedural atmospheric sky dome.
pub struct SkyPlugin;

impl Plugin for SkyPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<SkyMaterial> {
            prepass_enabled: false,
            ..default()
        })
        .add_systems(Startup, setup_sky_dome)
        .add_systems(Update, follow_camera_sky_dome);
    }
}

fn setup_sky_dome(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<SkyMaterial>>,
) {
    let mesh = meshes.add(Sphere::new(1.0).mesh().uv(32, 18));
    let material = materials.add(SkyMaterial {
        uniform: SkyUniform {
            sun_dir: Vec4::new(0.4, 0.85, 0.35, 0.85),
            fog_color: Vec4::new(0.5, 0.8, 1.0, 1.0),
            sky_factor: 1.0,
            cloud_coverage: 0.24,
            storm_dimming: 0.0,
            lightning_flash: 0.0,
        },
    });

    // Placed at radius 5,500m (outside 4,864m LOD horizon, inside 6,500m camera far plane)
    commands.spawn((
        SkyDome,
        MaterialMeshBundle {
            mesh,
            material,
            transform: Transform::from_scale(Vec3::splat(5500.0)),
            ..default()
        },
        NoFrustumCulling,
    ));
}

fn follow_camera_sky_dome(
    q_cam: Query<&GlobalTransform, With<crate::player::PlayerCamera>>,
    mut q_sky: Query<&mut Transform, With<SkyDome>>,
) {
    let Ok(cam_tf) = q_cam.get_single() else { return; };
    let pos = cam_tf.translation();
    for mut tf in q_sky.iter_mut() {
        tf.translation = pos;
    }
}
