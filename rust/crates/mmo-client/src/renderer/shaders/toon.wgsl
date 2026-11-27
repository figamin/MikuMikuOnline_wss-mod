struct Uniforms {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    light_dir: vec4<f32>,
    light_diffuse: vec4<f32>,
    light_ambient: vec4<f32>,
    camera_pos: vec4<f32>,
    mat_diffuse: vec4<f32>,
    mat_ambient: vec4<f32>,
    mat_specular: vec4<f32>,
    edge_color: vec4<f32>,
    params: vec4<f32>, // x: edge_size, y: has_tex, z: has_toon, w: is_outline
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(1) @binding(0) var diffuse_tex: texture_2d<f32>;
@group(1) @binding(1) var diffuse_sampler: sampler;
@group(1) @binding(2) var toon_tex: texture_2d<f32>;
@group(1) @binding(3) var toon_sampler: sampler;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) edge_scale: f32,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    var local_pos = in.pos;
    if (u.params.w > 0.5) {
        // Outline pass: extrude along normal
        local_pos = local_pos + normalize(in.normal) * (u.params.x * in.edge_scale);
    }
    let wp = u.model * vec4<f32>(local_pos, 1.0);
    out.clip_pos = u.view_proj * wp;
    out.world_pos = wp.xyz;
    out.world_normal = normalize((u.model * vec4<f32>(in.normal, 0.0)).xyz);
    out.uv = in.uv;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if (u.params.w > 0.5) {
        return u.edge_color;
    }

    var base_col = u.mat_diffuse;
    if (u.params.y > 0.5) {
        let texel = textureSample(diffuse_tex, diffuse_sampler, in.uv);
        base_col = base_col * texel;
    }
    if (base_col.a < 0.01) {
        discard;
    }

    let n = normalize(in.world_normal);
    let l = normalize(-u.light_dir.xyz);
    let ndotl = dot(n, l);
    let half_lambert = clamp(ndotl * 0.5 + 0.5, 0.01, 0.99);

    var toon_factor = vec3<f32>(1.0);
    if (u.params.z > 0.5) {
        toon_factor = textureSample(toon_tex, toon_sampler, vec2<f32>(0.5, 1.0 - half_lambert)).rgb;
    } else {
        let step_val = select(0.75, 1.0, ndotl > 0.0);
        toon_factor = vec3<f32>(step_val);
    }

    let lit_ambient = u.mat_ambient.rgb * u.light_ambient.rgb;
    let lit_diffuse = base_col.rgb * u.light_diffuse.rgb * max(ndotl, 0.0);
    var color = clamp(lit_ambient + base_col.rgb * 0.55 + lit_diffuse * 0.65, vec3<f32>(0.0), vec3<f32>(1.5)) * toon_factor;

    // Subtle specular highlight
    let v = normalize(u.camera_pos.xyz - in.world_pos);
    let h = normalize(l + v);
    let spec_pow = max(u.mat_specular.w, 1.0);
    let spec = pow(max(dot(n, h), 0.0), spec_pow) * 0.25;
    color = color + u.mat_specular.rgb * spec * u.light_diffuse.rgb;

    return vec4<f32>(color, base_col.a);
}
