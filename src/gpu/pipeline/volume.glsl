#version 330 core
uniform sampler2D u_field;
uniform int u_n, u_cols;
uniform vec2 u_atlas;

// Simulation coordinates are in box widths, Y up. Clamp within each slice before filtering.
vec2 tile(int z) {
    return vec2(z % u_cols, z / u_cols) * vec2(u_n, 2*u_n);
}
vec4 sampleGrid(sampler2D grid, vec3 pos) {
    vec3 dim = vec3(u_n, 2*u_n, u_n);
    vec3 g = clamp(pos*float(u_n), vec3(.5), dim-.5);
    int i = int(g.z-.5);
    vec4 a = textureLod(grid, (tile(i)+g.xy)/u_atlas, 0.);
    vec4 b = textureLod(grid, (tile(min(i+1,u_n-1))+g.xy)/u_atlas, 0.);
    return mix(a,b,fract(g.z-.5));
}
