struct ShadowUniforms {
    view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> u: ShadowUniforms;
@group(1) @binding(0) var shadow_tex: texture_2d<f32>;
@group(1) @binding(1) var shadow_sampler: sampler;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) alpha: f32,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha: f32,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    out.clip_pos = u.view_proj * vec4<f32>(in.pos, 1.0);
    out.uv = in.uv;
    out.alpha = in.alpha;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let texel = textureSample(shadow_tex, shadow_sampler, in.uv);
    return vec4<f32>(texel.rgb, texel.a * in.alpha);
}
