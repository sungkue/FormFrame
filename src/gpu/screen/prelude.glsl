#version 330 core
// screen pass prelude: the engine appends one uniform line per uniforms key your file does not declare, then your file, then main().
// Your file must not redeclare a name declared here or define main(); it may declare a uniforms key itself only as a uniform of the key's type (number float, 2-4 numbers vec2-vec4).
// Define vec4 transition(vec2 uv) (the gl-transitions contract): uv (0,0) = bottom-left, (1,1) = top-right of the picture; return display sRGB rgb 0..1 (main() clamps it); a is not used.
// Defaults: a float or vec2-vec4 uniform your file declares as `uniform <type> <name>; // = <value>` (value a number, or <type>(numbers) where one number fills every component) starts at that value; a uniforms key replaces it. Other uniform types and other value forms start at 0.
// main() writes the clamped rgb and copies the alpha of u_from at the same texel: in shot that byte holds the readback bits (hero, depth, vfx cover, actor slot), so masks describe the picture under the passes.
// Shot order: tonemap -> final fx -> screen passes in request order (each reads the previous one's output) -> readback -> chapters -> ui.
in vec2 v_uv; // 0..1 over the target; v_uv.y = 0 is row 0, the top of the picture
layout(location = 0) out vec4 out_rgba;
layout(location = 1) out vec4 ff_object;
// With facts_out, record this pass's foremost object/material and view depth in metres.
void ff_tag(int objectId,int materialId,float depthM) {
    ff_object=vec4(float(objectId),float(materialId),depthM,1.0);
}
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
// Optional linear mesh lighting: ff_lit_at(worldPoint,albedo,rough,metal,normal), ff_lit(albedo,rough,metal,normal) at the underlying pixel (background depth 1), ff_env(dir,rough).
// ff_particles(p,radius,blend) is a smooth union of spheres on the first 64 actor roots. For procedural reflections define float ff_sdf(vec3 p) in world metres and return ff_trace(uv,farM,albedo,rough,metal,reflections) with 0..4 bounces.
// ff_glass(incident,normal,iorRGB,rough) samples environment refraction and reflection. ff_display(linearRGB) encodes sRGB. These passes read scene shadows but do not write scene depth, IDs or SSR.
// Unpolarized, non-absorbing film on a dielectric in air. Samples R/G/B at 650/550/450 nm.
vec3 ff_film(float cosIncident, float filmIOR, float baseIOR, float thicknessNm) {
    float a=clamp(abs(cosIncident),0.00001,1.0);
    float n=max(1.0,filmIOR), m=max(1.0,baseIOR);
    float b=sqrt(max(1e-10,1.0-(1.0-a*a)/(n*n)));
    float c=sqrt(max(1e-10,1.0-(1.0-a*a)/(m*m)));
    vec2 r=vec2((a-n*b)/(a+n*b),(n*a-b)/(n*a+b));
    vec2 s=vec2((n*b-m*c)/(n*b+m*c),(m*b-n*c)/(m*b+n*c));
    vec3 phase=cos(12.566370614*n*b*max(0.0,thicknessNm)/vec3(650.,550.,450.));
    vec3 power=vec3(0.0);
    for(int i=0;i<2;++i) {
        vec3 crossTerm=2.0*r[i]*s[i]*phase;
        power+=0.5*(r[i]*r[i]+s[i]*s[i]+crossTerm)/(1.0+r[i]*r[i]*s[i]*s[i]+crossTerm);
    }
    return clamp(power,0.0,1.0);
}
float ff_round_box(vec3 p, vec3 halfSize, float bevel) {
    float r = clamp(bevel, 0.0, min(halfSize.x, min(halfSize.y, halfSize.z)));
    vec3 q = abs(p) - halfSize + r;
    return length(max(q, 0.0)) + min(max(q.x, max(q.y, q.z)), 0.0) - r;
}
float ff_capsule(vec3 p, vec3 a, vec3 b, float radius) {
    vec3 d = b - a;
    return length(p - a - d * clamp(dot(p-a,d) / max(dot(d,d),1e-20),0.0,1.0)) - radius;
}
// Six-sided prism with a pyramidal tip, growing from y=0.
float ff_crystal(vec3 p,float radius,float height,float growth) {
    float h=height*clamp(growth,0.0,1.0);
    if (h<=0.0) return 1e15;
    vec2 d=abs(p.xz);
    float face=max(d.x,dot(d,vec2(.5,.8660254)));
    return max(max(face-radius,-p.y),(face+p.y-h)*.70710678);
}
// Scan and rim mask for a surface. Line pitch and scroll speed are m and m/s.
float ff_hologram(vec3 p,vec3 n,vec3 viewDir,float pitch,float speed) {
    float phase=(p.y-speed*u_time)/max(abs(pitch),1e-6);
    float scan=0.5+0.5*cos(6.2831853*phase)*(1.0-smoothstep(.15,.5,fwidth(phase)));
    float rim=1.0-clamp(abs(dot(normalize(n),normalize(viewDir))),0.0,1.0);
    return mix(scan,1.0,rim*rim);
}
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
