#version 330 core
// screen pass prelude: the engine appends one uniform line per uniforms key your file does not declare, then your file, then main().
// Your file must not redeclare a name declared here or define main(); it may declare a uniforms key itself only as a uniform of the key's type (number float, 2-4 numbers vec2-vec4).
// Define vec4 transition(vec2 uv) (the gl-transitions contract): uv (0,0) = bottom-left, (1,1) = top-right of the picture; return display sRGB rgb 0..1 (main() clamps it); a is not used.
// Defaults: a float or vec2-vec4 uniform your file declares as `uniform <type> <name>; // = <value>` (value a number, or <type>(numbers) where one number fills every component) starts at that value; a uniforms key replaces it. Other uniform types and other value forms start at 0.
// main() writes the clamped rgb and copies the alpha of u_from at the same texel: in shot that byte holds the readback bits (hero, depth, vfx cover, actor slot), so masks describe the picture under the passes.
// Shot order: tonemap -> final fx -> screen passes in request order (each reads the previous one's output) -> readback -> chapters -> ui.
in vec2 v_uv; // 0..1 over the target; v_uv.y = 0 is row 0, the top of the picture
layout(location = 0) out vec4 out_rgba;
uniform sampler2D u_from; // the picture under this pass, display sRGB RGBA8, stored top-down (row 0 = top); read it with getFromColor
uniform sampler2D u_to; // the `to` image stretched to the frame, stored like u_from; without `to` the same picture as u_from; read it with getToColor
uniform int ff_to_solid; // 1 when `to` is a colour: getToColor returns ff_to_rgb
uniform vec3 ff_to_rgb; // the `to` colour / 255, display sRGB
uniform float progress; // 0..1: the pass window progress after ease
uniform float ratio; // output width / height
uniform float u_time; // output seconds of this frame: output frame / fps
uniform vec2 u_resolution; // output size, pixels
uniform int ff_has_depth; // 1 when ff_depth reads a scene (shot), else 0
uniform sampler2D u_scene_rt1; // shot only: opaque scene at render size, stored bottom-up, w = 1/depth along the view axis in world units (negative for emitters, 0 = background); before final-fx lens distortion
uniform sampler2D u_tex0; // textures slot 0, RGBA8 as stored (no sRGB decode), top row at t = 0 (sample vec2(uv.x, 1.0 - uv.y) for an upright image), REPEAT wrap
uniform sampler2D u_tex1; // textures slot 1, same rules as u_tex0
uniform sampler2D u_tex2; // textures slot 2, same rules as u_tex0
uniform sampler2D u_tex3; // textures slot 3, same rules as u_tex0
uniform int u_has_custom_tex[4]; // 1 for each bound u_texN slot
vec4 getFromColor(vec2 uv) { return texture(u_from, vec2(uv.x, 1.0 - uv.y)); }
vec4 getToColor(vec2 uv) { return ff_to_solid != 0 ? vec4(ff_to_rgb, 1.0) : texture(u_to, vec2(uv.x, 1.0 - uv.y)); }
// distance of the opaque scene along the view axis at picture uv, world units; 0 for background and outside shot
float ff_depth(vec2 uv) {
    if (ff_has_depth == 0) return 0.0;
    float iz = abs(texture(u_scene_rt1, uv).w);
    return iz > 0.0 ? 1.0 / iz : 0.0;
}
// Shot camera before lens distortion. A unit of ray parameter is one unit of view depth.
// For a normalized ray multiply both ff_near and any positive ff_depth by length(ff_ray_vector(uv)).
uniform vec3 ff_eye;
uniform vec3 ff_dx;
uniform vec3 ff_dy;
uniform vec3 ff_forward;
uniform int ff_ortho;
uniform float ff_near;
vec3 ff_ray_offset(vec2 uv) {
    vec2 px = (uv - 0.5) * u_resolution;
    return ff_dx * px.x + ff_dy * px.y;
}
vec3 ff_ray_origin(vec2 uv) {
    return ff_ortho != 0 ? ff_eye + ff_ray_offset(uv) : ff_eye;
}
vec3 ff_ray_vector(vec2 uv) {
    return ff_ortho != 0 ? ff_forward : ff_forward + ff_ray_offset(uv);
}
vec3 ff_world_at(vec2 uv, float viewDepth) {
    return ff_ray_origin(uv) + ff_ray_vector(uv) * viewDepth;
}
