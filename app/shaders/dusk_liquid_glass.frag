// Clean-room Dusklight Liquid Glass fragment shader (MIT).
// Computes a rounded-rectangle signed distance field (SDF) to apply lens-like
// edge refraction, subtle RGB chromatic dispersion, and specular rim highlights.
// Compatible with Flutter 3.29+ Impeller ImageFilter.shader backdrop pipeline.

#include <flutter/runtime_effect.glsl>

uniform vec2 uSize;        // Injected by Flutter ImageFilter.shader (input texture px)
uniform vec2 uOrigin;      // Top-left offset of glass rect in filter space
uniform vec2 uRectSize;    // Width & height of glass rect in px
uniform float uRadius;     // Corner radius in px
uniform float uRefraction; // 0.0 - 1.0 refraction displacement intensity
uniform float uThickness;  // Edge bezel band thickness in px
uniform float uChromatic;  // 0.0 - 1.0 RGB chromatic dispersion strength
uniform vec2 uLightDir;    // Normalized directional highlight vector
uniform vec4 uTint;        // RGBA glass surface tint

uniform sampler2D uTexture;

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

void main() {
  vec2 fragPx = FlutterFragCoord().xy;
  vec2 safeSize = max(uSize, vec2(1.0));
  vec2 safeRect = max(uRectSize, vec2(2.0));
  vec2 center = uOrigin + safeRect * 0.5;
  vec2 localP = fragPx - center;
  vec2 halfSize = safeRect * 0.5;
  float r = clamp(uRadius, 1.0, min(halfSize.x, halfSize.y));

  float dist = sdRoundRect(localP, halfSize, r);
  vec2 baseUv = clamp(fragPx / safeSize, vec2(0.0), vec2(1.0));

  if (dist > 0.0) {
    fragColor = texture(uTexture, baseUv);
    return;
  }

  float bezel = max(uThickness, 1.0);
  float depth = clamp(-dist, 0.0, bezel);
  float edgeT = 1.0 - (depth / bezel);
  float lensFactor = edgeT * edgeT;

  vec2 normal = sdRoundRectNormal(localP, halfSize, r);
  float maxShift = uRefraction * bezel * 0.42;
  vec2 offsetPx = -normal * lensFactor * maxShift;

  float dispPx = uChromatic * lensFactor * 2.5;
  vec2 uvR = clamp((fragPx + offsetPx + normal * dispPx) / safeSize, vec2(0.0), vec2(1.0));
  vec2 uvG = clamp((fragPx + offsetPx) / safeSize, vec2(0.0), vec2(1.0));
  vec2 uvB = clamp((fragPx + offsetPx - normal * dispPx) / safeSize, vec2(0.0), vec2(1.0));

  vec3 refracted = vec3(
    texture(uTexture, uvR).r,
    texture(uTexture, uvG).g,
    texture(uTexture, uvB).b
  );

  // Subtle saturation boost inside liquid glass so vibrant backdrops stay luminous.
  float luma = dot(refracted, vec3(0.2126, 0.7152, 0.0722));
  refracted = mix(vec3(luma), refracted, 1.24);

  // Apply translucent surface tint.
  vec3 tinted = mix(refracted, uTint.rgb, clamp(uTint.a * 0.35, 0.0, 0.65));

  // Directional specular rim highlight.
  vec2 light = normalize(length(uLightDir) > 0.001 ? uLightDir : vec2(-0.6, -0.8));
  float specTop = pow(max(dot(normal, light), 0.0), 3.0) * smoothstep(2.5, 0.0, -dist);
  float specRim = smoothstep(1.8, 0.0, -dist) * 0.16;
  vec3 finalRgb = clamp(tinted + vec3(specTop * 0.28 + specRim), 0.0, 1.0);

  fragColor = vec4(finalRgb, 1.0);
}
