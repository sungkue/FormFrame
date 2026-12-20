#pragma once
// Wire layout shared by the Apple host and Metal. SIMD float3 has 16-byte
// alignment in MSL, while FFT stores consecutive triples with 4-byte alignment.
#ifdef __METAL_VERSION__
typedef metal::packed_float3 PathVec;
#else
struct float3 { float x,y,z; };
struct float2 { float x,y; };
struct uint4 { unsigned x,y,z,w; };
using PathVec = float3;
#endif
struct Vertex { PathVec p,n; struct {float x,y;} uv; PathVec color; };
struct Mat {
    PathVec base;
    float metallic,roughness,normalScale;
    int baseMap,mrMap,normalMap;
    PathVec emission;
};
struct Camera { PathVec pos,target; float fov,roll; };
struct TextureInfo { unsigned offset,width,height; };
struct Params {
    int ew,eh;
    Camera camera;
    int width,height,spp,depth,seed;
    float guideCell;
    int pilot;
    unsigned nTriangles;
    int sampleStart,batch;
    int hasSSS;
    float nearClip,ior;
    int glassMaterial;
    float density;
    PathVec albedo,lower,upper;
    int hasLights,hasInverse,writeDepth;
    float focusDist,lensRadius;
};
static_assert(sizeof(Vertex)==44 && sizeof(Mat)==48 && sizeof(Camera)==32, "FFT layout mismatch");
static_assert(sizeof(TextureInfo)==12 && sizeof(Params)==156, "Metal parameter layout mismatch");
