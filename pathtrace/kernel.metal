#include <metal_stdlib>
#include <metal_raytracing>
using namespace metal;
using namespace metal::raytracing;

// SHARED

// The host specializes these for each scene. Keep offline xcrun builds valid.
#ifndef FF_FLAT
#define FF_FLAT (ctx.p.ew==1 && ctx.p.eh==1)
#endif
#ifndef FF_GUIDE
#define FF_GUIDE (ctx.p.guideCell > 0.f)
#define FF_MEDIUM (ctx.p.density != 0.f)
#define FF_GLASS (ctx.p.glassMaterial >= 0)
#define FF_LIGHTS (ctx.p.hasLights != 0)
#define FF_SSS (ctx.p.hasSSS != 0)
#endif

struct Scene {
    constant Params &p;
    primitive_acceleration_structure gas;
    device const Vertex *vertices;
    device const uint4 *triangles;
    device const Mat *materials;
    device const float2 *energy;
    device const uint *sobol;
    device const packed_float3 *env;
    device const float *cdf;
    device const int *inverse;
    device packed_float3 *pixels;
    device atomic_float *guide;
    device const float *lightCdf;
    device const TextureInfo *textures;
    device const uchar4 *texels;
};

inline uint trace(thread const Scene &ctx, float3 o, float3 d, bool shadow,
                  thread uint &u, thread uint &v, float farT = 1.e30f, uint mask = 255) {
    (void)mask; // Metal traverses a single static mesh with no instance masks.
    intersector<triangle_data> query;
    query.assume_geometry_type(geometry_type::triangle);
    query.accept_any_intersection(shadow);
    auto hit = query.intersect(ray(o,d,0.f,farT),ctx.gas);
    if (hit.type == intersection_type::none) return ~0u;
    u = as_type<uint>(hit.triangle_barycentric_coord.x);
    v = as_type<uint>(hit.triangle_barycentric_coord.y);
    return hit.primitive_id;
}

inline float4 texel(thread const Scene &ctx, TextureInfo t, uint x, uint y, bool srgb) {
    uchar4 c = ctx.texels[t.offset + y*t.width + x];
    if (srgb) return float4(srgbToLinear[c.r],srgbToLinear[c.g],srgbToLinear[c.b],float(c.a)/255.f);
    return float4(c) / 255.f;
}

inline float4 bilinear(thread const Scene &ctx, TextureInfo t, float u, float v, bool srgb) {
    float2 xy = fract(float2(u,v))*float2(t.width,t.height)-.5f;
    float2 f = fract(xy);
    uint x = xy.x<0 ? t.width-1 : uint(xy.x);
    uint y = xy.y<0 ? t.height-1 : uint(xy.y);
    uint x1 = x+1==t.width ? 0u : x+1;
    uint y1 = y+1==t.height ? 0u : y+1;
    return mix(mix(texel(ctx,t,x,y,srgb),texel(ctx,t,x1,y,srgb),f.x),
               mix(texel(ctx,t,x,y1,srgb),texel(ctx,t,x1,y1,srgb),f.x),f.y);
}

// INTEGRATOR

kernel void renderPath(constant Params &p [[buffer(0)]],
    primitive_acceleration_structure gas [[buffer(1)]],
    device const Vertex *vertices [[buffer(2)]],
    device const uint4 *triangles [[buffer(3)]],
    device const Mat *materials [[buffer(4)]],
    device const float2 *energy [[buffer(5)]],
    device const uint *sobol [[buffer(6)]],
    device const packed_float3 *env [[buffer(7)]],
    device const float *cdf [[buffer(8)]],
    device const int *inverse [[buffer(9)]],
    device packed_float3 *pixels [[buffer(10)]],
    device atomic_float *guide [[buffer(11)]],
    device const float *lightCdf [[buffer(12)]],
    device const TextureInfo *textures [[buffer(13)]],
    device const uchar4 *texels [[buffer(14)]],
    uint2 k [[thread_position_in_grid]]) {
    if (k.x>=uint(p.width) || k.y>=uint(p.height)) return;
    Scene ctx{p,gas,vertices,triangles,materials,energy,sobol,env,cdf,inverse,
              pixels,guide,lightCdf,textures,texels};
    // RAYGEN
}
