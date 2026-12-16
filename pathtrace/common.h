#pragma once
#include <cuda_runtime.h>
#include <optix.h>
#include "energy.h"
struct Vertex {float3 p,n; struct {float x,y;} uv; float3 color;};
struct Mat {float3 base; float metallic; float roughness; float normalScale; int baseMap, mrMap, normalMap; float3 emission;};
static_assert(sizeof(Vertex)==44 && sizeof(Mat)==48, "IR mismatch");
struct Camera {float3 pos,target; float fov,roll;};
struct Params {
 OptixTraversableHandle gas;
 Vertex *vertices; uint4 *triangles; Mat *materials;
 cudaTextureObject_t *textures;
 // Different lanes fetch different entries. Avoid serial constant-memory reads.
 const float2 (*energy)[E_RES+2];
 const unsigned (*sobol)[64];
 float3 *env; float *cdf; int *inverse; int ew,eh;
 Camera camera;
 int width,height,spp,depth,seed;
 float3 *pixels;
 float *guide; float guideCell; int pilot;
 float *lightCdf; unsigned nTriangles;
 int sampleStart,batch;
 int hasSSS; float nearClip; float ior; int glassMaterial; float density; float3 albedo,lower,upper;
 int writeDepth,flatSky;
};
