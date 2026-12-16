#include <algorithm>
#include <cmath>
#include <cstdint>
#ifdef __APPLE__
#include <dispatch/dispatch.h>
#include <arm_neon.h>
#define TRAVEL_EXPORT __attribute__((visibility("default")))
#else
#define TRAVEL_EXPORT __declspec(dllexport)
#endif

// Borrow immutable RGB8 and camera-space Z planes for this call only.
struct View {
    const uint8_t *rgb;
    const float *depth;
    float m[12];  // current pixel ray and origin into this camera
};

static float interpolate(float a, float b, float t) { return a + t * (b - a); }

extern "C" TRAVEL_EXPORT void travel_v1(
    const View *views, int count, int center, int w, int h, uint8_t *out) {
    const View &current = views[center];
    // Keep GPU resources available for tracing and OIDN.
    auto row = [&](int y) {
        for (int x = 0; x < w; ++x) {
            int i = y * w + x;
            const uint8_t *rgb = current.rgb + 3*i;
            float d = current.depth[i];
            float sum[3] = {float(rgb[0]), float(rgb[1]), float(rgb[2])};
            float weight = 1;
            for (int step = -1; d > 0 && step <= 1; step += 2) {
                // Stop at the first occlusion in each direction. A farther
                // view must never fill a disoccluded edge across that gap.
                for (int j = center + step; j >= 0 && j < count; j += step) {
                    const View &source = views[j];
                    const float *m = source.m;
                    float z = (m[8]*x + m[9]*y + m[10])*d + m[11];
                    if (!(z > 0)) break;
                    float u = ((m[0]*x + m[1]*y + m[2])*d + m[3])/z;
                    float v = ((m[4]*x + m[5]*y + m[6])*d + m[7])/z;
                    if (!(u >= 1 && v >= 1 && u < w-2 && v < h-2)) break;
                    int base = int(v)*w + int(u);
                    float fx = u - int(u), fy = v - int(v);
                    const float *p = source.depth + base;
                    float lo = std::min(std::min(p[0], p[1]), std::min(p[w], p[w+1]));
                    float hi = std::max(std::max(p[0], p[1]), std::max(p[w], p[w+1]));
                    if (lo <= 0 || hi-lo > .065f*z) break;
#ifdef __APPLE__
                    // Four exact reciprocals at once, without a second depth plane.
                    auto taps = vcombine_f32(vld1_f32(p), vld1_f32(p+w));
                    auto invZ = vdivq_f32(vdupq_n_f32(1.f), taps);
                    float inv = interpolate(interpolate(invZ[0], invZ[1], fx),
                                            interpolate(invZ[2], invZ[3], fx), fy);
#else
                    float inv = interpolate(interpolate(1/p[0], 1/p[1], fx),
                                            interpolate(1/p[w], 1/p[w+1], fx), fy);
#endif
                    if (!(std::abs(inv*z - 1) <= .006f)) break;
                    float value[3], delta = 0;
                    for (int k = 0; k < 3; ++k) {
                        const uint8_t *a = source.rgb + 3*base + k;
                        value[k] = interpolate(interpolate(a[0], a[3], fx),
                                               interpolate(a[3*w], a[3*w+3], fx), fy);
                        delta = std::max(delta, std::abs(value[k] - rgb[k]));
                    }
                    if (delta >= 30) break;
                    float scale = std::min(1.f, (30-delta)/12) * (1-.055f*std::abs(j-center));
                    weight += scale;
                    for (int k = 0; k < 3; ++k) sum[k] += scale*value[k];
                }
            }
            for (int k = 0; k < 3; ++k) out[3*i+k] = uint8_t(sum[k]/weight + .5f);
        }
    };
#ifdef __APPLE__
    // Synchronous dispatch keeps the borrowed NumPy planes alive. Schedule
    // several rows together and let GCD balance performance/efficiency cores.
    dispatch_apply((h + 7) / 8, DISPATCH_APPLY_AUTO, ^(size_t block) {
        int start = int(block) * 8;
        for (int y = start; y < std::min(start + 8, h); ++y) row(y);
    });
#else
    #pragma omp parallel for num_threads(8) schedule(static)
    for (int y = 0; y < h; ++y) row(y);
#endif
}
