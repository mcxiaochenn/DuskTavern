// Clean-room Dusklight Liquid Glass fragment shader (MIT).
// Single-pass backdrop shader operating strictly in Impeller's physical-pixel
// `uSize` space so refraction, dispersion, soft blur, and specular rim
// highlights stay aligned across every DPR and unbounded layout container.
// Compatible with Flutter 3.29+ Impeller ImageFilter.shader pipeline.

#include <flutter/runtime_effect.glsl>

uniform vec2 uSize;          // Indices 0..1: auto-populated by Impeller (physical px)
uniform float uRadiusRatio;  // Index 2: corner radius / min(w, h) in [0.02, 0.5]
uniform float uRefraction;   // Index 3: refraction displacement strength [0.0, 1.0]
uniform float uBlurNorm;     // Index 4: soft backdrop blur strength [0.0, 1.0]
uniform float uOpacity;      // Index 5: translucency slider (0=denser, 1=airier)
uniform float uChromatic;    // Index 6: RGB chromatic dispersion strength [0.0, 1.0]
uniform float uIsLight;      // Index 7: 1.0 for light theme, 0.0 for dark theme
uniform vec4 uTint;          // Indices 8..11: glass surface tint RGBA

uniform sampler2D uTexture;  // Sampler 0: auto-bound backdrop texture

out vec4 fragColor;

float sdRoundRect(vec2 p, vec2 halfSize, float r) {
  vec2 q = abs(p) - halfSize + vec2(r);
  return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

vec2 sdRoundRectNormal(vec2 p, vec2 halfSize, float r) {
  const float eps = 1.0;
  float dx = sdRoundRect(p + vec2(eps, 0.0), halfSize, r) - sdRoundRect(p - vec2(eps, 0.0), halfSize, r);
  float dy = sdRoundRect(p + vec2(0.0, eps), halfSize, r) - sdRoundRect(p - vec2(0.0, eps), halfSize, r);
  vec2 g = vec2(dx, dy);
  float len = length(g);
  return len > 0.0001 ? g / len : vec2(0.0, -1.0);
}

vec2 pxToUv(vec2 px, vec2 size) {
  vec2 uv = clamp(px / size, vec2(0.001), vec2(0.999));
  #ifdef IMPELLER_TARGET_OPENGLES
  uv.y = 1.0 - uv.y;
  #endif
  return uv;
}

// Lightweight 9-tap circular kernel smoothing nearest-neighbor backdrop sampling
// while keeping the curved liquid bezel visibly sharper than the frosted center.
vec3 sampleSoft(vec2 centerPx, vec2 size, float radiusPx) {
  if (radiusPx <= 0.4) {
    return texture(uTexture, pxToUv(centerPx, size)).rgb;
  }
  vec3 acc = texture(uTexture, pxToUv(centerPx, size)).rgb * 0.24;
  const float diag = 0.70710678;
  acc += texture(uTexture, pxToUv(centerPx + vec2(radiusPx, 0.0), size)).rgb * 0.11;
  acc += texture(uTexture, pxToUv(centerPx + vec2(-radiusPx, 0.0), size)).rgb * 0.11;
  acc += texture(uTexture, pxToUv(centerPx + vec2(0.0, radiusPx), size)).rgb * 0.11;
  acc += texture(uTexture, pxToUv(centerPx + vec2(0.0, -radiusPx), size)).rgb * 0.11;
  acc += texture(uTexture, pxToUv(centerPx + vec2(radiusPx * diag, radiusPx * diag), size)).rgb * 0.08;
  acc += texture(uTexture, pxToUv(centerPx + vec2(-radiusPx * diag, radiusPx * diag), size)).rgb * 0.08;
  acc += texture(uTexture, pxToUv(centerPx + vec2(radiusPx * diag, -radiusPx * diag), size)).rgb * 0.08;
  acc += texture(uTexture, pxToUv(centerPx + vec2(-radiusPx * diag, -radiusPx * diag), size)).rgb * 0.08;
  return acc;
}

void main() {
  vec2 fragPx = FlutterFragCoord().xy;
  vec2 safeSize = max(uSize, vec2(2.0));
  float minDim = min(safeSize.x, safeSize.y);
  vec2 halfSize = safeSize * 0.5;
  vec2 localP = fragPx - halfSize;

  float r = clamp(uRadiusRatio * minDim, 2.0, minDim * 0.5);
  float dist = sdRoundRect(localP, halfSize, r);

  if (dist > 0.5) {
    fragColor = texture(uTexture, pxToUv(fragPx, safeSize));
    return;
  }

  float bezel = clamp(minDim * 0.34, 12.0, 96.0);
  float edgeT = clamp(1.0 - (max(-dist, 0.0) / bezel), 0.0, 1.0);
  float lens = edgeT * edgeT * (3.0 - 2.0 * edgeT);

  vec2 normal = sdRoundRectNormal(localP, halfSize, r);
  float maxShift = clamp(uRefraction, 0.0, 1.0) * bezel * 0.55;
  vec2 offsetPx = -normal * lens * maxShift;

  // Keep the curved bezel crisper than the frosted interior so bent lines pop.
  float blurRadiusPx = clamp(uBlurNorm, 0.0, 1.0) * minDim * 0.055 * (1.0 - lens * 0.55);

  float dispPx = clamp(uChromatic, 0.0, 1.0) * lens * (bezel * 0.14);
  vec3 refracted;
  if (dispPx > 0.2) {
    float cR = sampleSoft(fragPx + offsetPx + normal * dispPx, safeSize, blurRadiusPx * 0.75).r;
    float cG = sampleSoft(fragPx + offsetPx, safeSize, blurRadiusPx).g;
    float cB = sampleSoft(fragPx + offsetPx - normal * dispPx, safeSize, blurRadiusPx * 0.75).b;
    refracted = vec3(cR, cG, cB);
  } else {
    refracted = sampleSoft(fragPx + offsetPx, safeSize, blurRadiusPx);
  }

  // Gentle chroma boost keeps refracted backdrops vivid behind glass.
  float luma = dot(refracted, vec3(0.2126, 0.7152, 0.0722));
  refracted = clamp(mix(vec3(luma), refracted, 1.18), 0.0, 1.0);

  // Single authoritative tint mix driven purely by the translucency slider.
  float opacityT = clamp(uOpacity, 0.0, 1.0);
  float tintWeight = mix(
    uIsLight > 0.5 ? 0.42 : 0.36,
    uIsLight > 0.5 ? 0.10 : 0.08,
    opacityT
  );
  vec3 tinted = mix(refracted, uTint.rgb, tintWeight);

  // Dual directional specular rim highlights + subtle Fresnel glow.
  float edgePx = max(-dist, 0.0);
  float rimMask = smoothstep(max(minDim * 0.08, 3.0), 0.0, edgePx);
  vec2 primaryLight = normalize(vec2(-0.62, -0.78));
  vec2 bounceLight = normalize(vec2(0.62, 0.78));
  float specTop = pow(max(dot(normal, primaryLight), 0.0), 2.4) * rimMask;
  float specBottom = pow(max(dot(normal, bounceLight), 0.0), 2.8) * rimMask;
  float fresnel = pow(edgeT, 3.2) * (uIsLight > 0.5 ? 0.18 : 0.14);

  float highlightGain = uIsLight > 0.5 ? 0.46 : 0.34;
  float bounceGain = uIsLight > 0.5 ? 0.24 : 0.20;
  vec3 finalRgb = clamp(
    tinted + vec3(specTop * highlightGain + specBottom * bounceGain + fresnel),
    0.0,
    1.0
  );

  fragColor = vec4(finalRgb, 1.0);
}
