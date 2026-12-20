#pragma once

// Jittered pinhole or thin-lens ray. Pixel (0,0) is top left; fov is vertical, in degrees.
D float3 primary(int x, int y, float jx, float jy, float lu, float lv, float3 &origin, float3 &dir) {
  const Camera &cam = params.camera;
  float3 fwd = norm(sub(cam.target, cam.pos));

  // cross(fwd, worldY) = (-fwd.z, 0, fwd.x); it vanishes looking straight up or down, so use +X there.
  float3 right0 = fwd.x * fwd.x + fwd.z * fwd.z > 1e-12f
                      ? norm(make_float3(-fwd.z, 0.f, fwd.x))
                      : make_float3(1.f, 0.f, 0.f);
  float3 up0 = cross(right0, fwd);

  // Positive roll turns up toward right.
  float roll = cam.roll * (PI / 180.f);
  float c = cosf(roll), s = sinf(roll);
  float3 right = sub(mul(right0, c), mul(up0, s));
  float3 up = add(mul(up0, c), mul(right0, s));

  float halfH = tanf(cam.fov * (PI / 360.f));
  float halfW = halfH * float(params.width) / float(params.height);
  float sx = (2.f * (float(x) + jx) / float(params.width) - 1.f) * halfW;
  float sy = (1.f - 2.f * (float(y) + jy) / float(params.height)) * halfH;

  float3 ray = add(fwd, add(mul(right, sx), mul(up, sy)));
  if (lu != 0.f || lv != 0.f) {
    float3 lens = add(mul(right, lu), mul(up, lv));
    origin = add(cam.pos, lens);
    dir = norm(sub(mul(ray, params.focusDist), lens));
  } else {
    origin = cam.pos;
    dir = norm(ray);
  }
  if(params.nearClip>0)origin=add(origin,mul(dir,params.nearClip/dot(fwd,dir)));
  return fwd;
}

// One axis of Waechter & Binder, Ray Tracing Gems ch. 6: ULP steps, or a fixed step near zero where ULPs get too small.
D float rayOffsetAxis(float p, float n) {
  if (fabsf(p) < 1.f / 32.f) return p + n * (1.f / 65536.f);
  int ulps = int(256.f * n);
  return __int_as_float(__float_as_int(p) + (p < 0.f ? -ulps : ulps));
}

// ng: unit geometric normal, facing the side the new ray leaves from. eps: Surface::eps at p.
D float3 offsetRay(float3 p, float3 ng, float eps) {
  return add(make_float3(rayOffsetAxis(p.x, ng.x), rayOffsetAxis(p.y, ng.y), rayOffsetAxis(p.z, ng.z)), mul(ng, eps));
}
