#import bevy_pbr::mesh_functions::{get_world_from_local, mesh_position_local_to_clip}
#import bevy_pbr::mesh_view_bindings as view_bindings

struct VertexInput {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
};

struct LODEnvironmentUniform {
    near_voxel_radius: f32,
    fog_start: f32,
    fog_end: f32,
    sky_factor: f32,
    fog_color: vec4<f32>,
};

@group(2) @binding(0) var<uniform> env: LODEnvironmentUniform;

@vertex
fn vertex(input: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let model = get_world_from_local(input.instance_index);
    let world_pos = model * vec4<f32>(input.position, 1.0);
    out.world_position = world_pos;
    out.clip_position = mesh_position_local_to_clip(model, vec4<f32>(input.position, 1.0));
    out.normal = input.normal;
    out.color = input.color;
    return out;
}

#ifdef PREPASS_PIPELINE
@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let cam_pos = view_bindings::view.world_position;
    let d_vec = in.world_position.xz - cam_pos.xz;
    let dist_sq = dot(d_vec, d_vec);
    let near_r = env.near_voxel_radius;
    if dist_sq < near_r * near_r {
        discard;
    }
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
#else
@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let cam_pos = view_bindings::view.world_position;
    let d_vec = in.world_position.xz - cam_pos.xz;
    let dist_sq = dot(d_vec, d_vec);
    let near_r = env.near_voxel_radius;

    // 🚀 核心防線：使用平方距離進行快速早期剔除，避開百萬次像素級平方根運算 (sqrt)！
    // 確保玩家近處 100% 只有純粹 3D 方塊，絕不允許任何遠景網格穿模！
    if dist_sq < near_r * near_r {
        discard;
    }

    let dist = sqrt(dist_sq);

    // 🌞 晝夜光照強度同步 (Day/Night Light Scaling)
    // 嚴格對齊 voxel.wgsl 之感官光照衰減曲線，晝夜變換時遠山與近景方塊同步變暗與亮起：
    let light_ratio = clamp(env.sky_factor, 0.05, 1.0);
    let shadow_intensity = light_ratio * (0.25 + 0.75 * light_ratio);

    let lit_rgb = in.color.rgb * shadow_intensity;

    // 遠景大氣迷霧平滑過渡至地平線天空色 (380m ~ 1,800m)
    let fog_range = max(env.fog_end - env.fog_start, 1.0);
    let fog_factor = clamp((dist - env.fog_start) / fog_range, 0.0, 1.0);
    let final_rgb = mix(lit_rgb, env.fog_color.rgb, fog_factor);
    let final_alpha = mix(in.color.a, 1.0, fog_factor);

    return vec4<f32>(final_rgb, final_alpha);
}
#endif
