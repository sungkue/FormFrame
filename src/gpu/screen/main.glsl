

void main() {
    ff_object=vec4(0.0);
    vec2 uv = vec2(v_uv.x, 1.0 - v_uv.y);
    out_rgba = vec4(clamp(transition(uv).rgb,0.0,1.0), texture(u_from, v_uv).a);
}
