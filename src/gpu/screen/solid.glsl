#define FF_SOLID_GLASS
uniform vec3 center; // = vec3(0.0)
uniform vec3 size; // = vec3(1.0)
uniform float bevel; // = 0.04
uniform vec3 travel; // = vec3(0.0)
uniform float yaw_deg; // = 0.0
uniform float spin_deg; // = 0.0
uniform vec3 albedo; // = vec3(0.7)
uniform float roughness; // = 0.22
uniform float metallic; // = 1.0
uniform float bounces; // = 0.0
uniform float glass; // = 0.0
uniform vec3 ior_rgb; // = vec3(1.5)

float ff_sdf(vec3 p) {
    p -= center + travel * progress;
    float a = radians(yaw_deg + progress * spin_deg);
    p.xz = mat2(cos(a),sin(a),-sin(a),cos(a)) * p.xz;
    return ff_round_box(p, 0.5 * size, bevel);
}

vec4 transition(vec2 uv) {
    float farM = distance(ff_ray_origin(uv), center + travel * progress) + length(size);
    return ff_trace(uv, farM, albedo, roughness, metallic, int(bounces));
}
