#pragma once
// Homogeneous participating medium: grey extinction, RGB single-scattering albedo, isotropic phase.
// Include after common.h and the D / PI / rnd definitions. Does not read `params`.
//
// Path loop (ray direction unit length, medium fills the whole segment):
//   MedSample s = med_sample(m, hitDistance, rng);
//   throughput = mul(throughput, s.weight);
//   if (s.scattered) { origin = add(origin, mul(dir, s.t)); /* NEE here */ dir = med_phase_sample(rng); }
//   else             { shade the surface or environment as usual }
// NEE at a scatter vertex:
//   throughput * med_phase() * med_transmittance(m, lightDistance) * Le / lightPdf

// density: extinction sigma_t = sigma_a + sigma_s, in 1/world unit, >= 0; 0 means vacuum.
// albedo:  sigma_s / sigma_t per channel, each in [0,1].
struct MedHomog { float density; float3 albedo; };

// t:         distance to the scatter point, or tmax when the segment is crossed.
// weight:    throughput factor with transmittance already divided by its pdf; never multiply by it again.
// scattered: true = event inside the medium, false = reached tmax.
struct MedSample { float t; float3 weight; bool scattered; };

// In:  dist >= 0 in world units, may be INFINITY.
// Out: exp(-density * dist), the same for every channel. Use for shadow rays, not after med_sample.
D float med_transmittance(const MedHomog &m, float dist) {
    return m.density > 0.f ? expf(-m.density * dist) : 1.f; // branch avoids 0 * INFINITY = NaN
}

// Samples free flight with pdf density * exp(-density * t).
// In:  tmax = distance to the next surface or medium exit, INFINITY on a miss; rng is advanced if density > 0.
// Out: scatter: weight = sigma_s * T / (sigma_t * T) = albedo.  Crossing: weight = T / P(t >= tmax) = 1.
D MedSample med_sample(const MedHomog &m, float tmax, Rng &rng) {
    if (m.density > 0.f) {
        float t = -logf(1.f - rnd(rng)) / m.density; // rnd < 1, so the log stays finite
        if (t < tmax) return {t, m.albedo, true};
    }
    return {tmax, make_float3(1.f, 1.f, 1.f), false};
}

// Out: isotropic phase value in 1/sr. Equals the solid-angle pdf of med_phase_sample (use it for MIS).
D float med_phase() { return 1.f / (4.f * PI); }

// Out: unit world-space direction, uniform over the sphere. phase / pdf = 1, so no throughput change.
D float3 med_phase_sample(Rng &rng) {
    float z = 1.f - 2.f * rnd(rng);
    float phi = 2.f * PI * rnd(rng);
    float r = sqrtf(fmaxf(0.f, 1.f - z * z));
    return make_float3(r * cosf(phi), r * sinf(phi), z);
}
