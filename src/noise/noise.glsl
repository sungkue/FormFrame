uint ff_hash(uint seed, ivec3 c) {
    uint h = seed ^ (uint(c.x)*0x8da6b343u) ^ (uint(c.y)*0xd8163841u) ^ (uint(c.z)*0xcb1ab31fu);
    h ^= h >> 16; h *= 0x7feb352du; h ^= h >> 15; h *= 0x846ca68bu; return h ^ (h >> 16);
}
float ff_signed(uint h) { return float(h >> 8) / 8388607.5 - 1.0; }
vec3 ff_fade(vec3 f) { return f*f*f*(f*(f*6.0-15.0)+10.0); }
vec3 ff_grad3(uint h) {
    h %= 12u; float s=(h&1u)==0u ? 1.0 : -1.0; float t=(h&2u)==0u ? 1.0 : -1.0;
    return (h<4u ? vec3(s,t,0) : h<8u ? vec3(s,0,t) : vec3(0,s,t))*0.7071067811865476;
}
vec2 ff_grad2(uint h) {
    h &= 7u; if (h==0u) return vec2(1,0); if (h==1u) return vec2(-1,0); if (h==2u) return vec2(0,1); if (h==3u) return vec2(0,-1);
    return vec2((h&1u)==0u ? 1.0 : -1.0,(h&2u)==0u ? 1.0 : -1.0)*0.7071067811865476;
}
float ff_noise3(uint seed, vec3 p, bool gradient) {
    ivec3 base=ivec3(floor(p)); vec3 f=p-vec3(base), w=ff_fade(f); float sum=0.0;
    for(int z=0;z<2;z++) for(int y=0;y<2;y++) for(int x=0;x<2;x++) {
        ivec3 o=ivec3(x,y,z); uint h=ff_hash(seed,base+o); vec3 t=mix(vec3(1)-w,w,vec3(o));
        sum += t.x*t.y*t.z*(gradient ? dot(ff_grad3(h),f-vec3(o)) : ff_signed(h));
    } return sum;
}
float ff_noise2(uint seed, vec2 p, bool gradient) {
    ivec2 base=ivec2(floor(p)); vec2 f=p-vec2(base), w=ff_fade(vec3(f,0)).xy; float sum=0.0;
    for(int y=0;y<2;y++) for(int x=0;x<2;x++) { ivec2 o=ivec2(x,y); uint h=ff_hash(seed,ivec3(base+o,0)); vec2 t=mix(vec2(1)-w,w,vec2(o)); sum+=t.x*t.y*(gradient ? dot(ff_grad2(h),f-vec2(o)) : ff_signed(h)); } return sum;
}
float ff_value(uint seed, vec2 p) { return ff_noise2(seed,p,false); }
float ff_value(uint seed, vec3 p) { return ff_noise3(seed,p,false); }
float ff_perlin(uint seed, vec2 p) { return ff_noise2(seed,p,true); }
float ff_perlin(uint seed, vec3 p) { return ff_noise3(seed,p,true); }
vec2 ff_cellular(uint seed, vec3 p, float jitter) {
    ivec3 b=ivec3(floor(p)); vec2 best=vec2(1e20);
    for(int z=-3;z<=3;z++) for(int y=-3;y<=3;y++) for(int x=-3;x<=3;x++) {
        ivec3 c=b+ivec3(x,y,z); uint h=ff_hash(seed,c); vec3 v=vec3(ff_signed(ff_hash(h,ivec3(0,0,0))),ff_signed(ff_hash(h,ivec3(1,0,0))),ff_signed(ff_hash(h,ivec3(2,0,0))));
        vec3 d=vec3(c)+0.5+0.5*jitter*v-p; float n=dot(d,d); if(n<best.x) best=vec2(n,best.x); else if(n<best.y) best.y=n;
    } return sqrt(best);
}
vec2 ff_cellular(uint seed, vec2 p, float jitter) {
    ivec2 b=ivec2(floor(p)); vec2 best=vec2(1e20);
    for(int y=-3;y<=3;y++) for(int x=-3;x<=3;x++) { ivec2 c=b+ivec2(x,y); uint h=ff_hash(seed,ivec3(c,0)); vec2 v=vec2(ff_signed(ff_hash(h,ivec3(0,0,0))),ff_signed(ff_hash(h,ivec3(1,0,0)))); vec2 d=vec2(c)+0.5+0.5*jitter*v-p; float n=dot(d,d); if(n<best.x) best=vec2(n,best.x); else if(n<best.y) best.y=n; } return sqrt(best);
}
float ff_fbm(uint seed, vec3 p, int octaves, float lacunarity, float gain) { float sum=0.0, amp=1.0, norm=0.0; for(int i=0;i<octaves;i++) {sum+=amp*ff_perlin(seed+uint(i),p); norm+=amp; amp*=gain; p*=lacunarity;} return norm==0.0 ? 0.0 : sum/norm; }
float ff_fbm(uint seed, vec2 p, int octaves, float lacunarity, float gain) { float sum=0.0, amp=1.0, norm=0.0; for(int i=0;i<octaves;i++) {sum+=amp*ff_perlin(seed+uint(i),p); norm+=amp; amp*=gain; p*=lacunarity;} return norm==0.0 ? 0.0 : sum/norm; }
vec3 ff_curl3(uint seed, vec3 p, float e) {
    vec3 x=vec3(e,0,0), y=vec3(0,e,0), z=vec3(0,0,e);
    return vec3(ff_perlin(seed+2u,p+y)-ff_perlin(seed+2u,p-y)-ff_perlin(seed+1u,p+z)+ff_perlin(seed+1u,p-z), ff_perlin(seed,p+z)-ff_perlin(seed,p-z)-ff_perlin(seed+2u,p+x)+ff_perlin(seed+2u,p-x), ff_perlin(seed+1u,p+x)-ff_perlin(seed+1u,p-x)-ff_perlin(seed,p+y)+ff_perlin(seed,p-y))/(2.0*e);
}
