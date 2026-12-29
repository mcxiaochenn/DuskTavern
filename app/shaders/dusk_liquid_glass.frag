// Clean-room Dusklight Analytical SDF Liquid Glass Shader (MIT).
// Single-pass Impeller ImageFilter.shader using closed-form rounded-rectangle
// SDF + exact analytical gradient (zero dFdx/dFdy, zero offline geometry matte,
// zero 2x2 quad aliasing artifacts) with physical Snell refraction, RGB
// chromatic dispersion, clamped specular bevel lighting, and sub-pixel edge AA.

#include <flutter/runtime_effect.glsl>

// Indices 0..1: auto-populated by Impeller (physical backdrop texture size).
uniform vec2 uSize;
// Indices 2..3: component center in physical screen pixels.
uniform vec2 uRectCenter;
// Indices 4..5: component half-width / half-height in physical pixels.
uniform vec2 uRectHalfSize;
// Index 6: corner radius in physical pixels (clamped to min(halfW, halfH)).
uniform float uRadiusPx;
// Index 7: rim optical bezel thickness in physical pixels.
uniform float uThicknessPx;
// Index 8: refractive index (1.0 = flat .. 1.48 = strong convex lens).
uniform float uRefractiveIndex;
// Index 9: RGB chromatic dispersion strength (0.0 .. 0.42).
uniform float uChromaticAberration;
// Index 10: directional specular rim intensity (0.0 .. 1.0).
uniform float uLightIntensity;
// Index 11: ambient rim glow strength (0.0 .. 0.4).
uniform float uAmbientStrength;
// Index 12: chroma saturation boost (1.0 .. 1.4).
uniform float uSaturation;
// Index 13: overall effect visibility / morph progress (0.0 .. 1.0).
uniform float uVisibility;
// Indices 14..17: glass tint RGBA (unpremultiplied).
uniform vec4 uGlassColor;
// Index 18: 1.0 for light theme, 0.0 for dark theme.
uniform float uIsLight;
// Index 19: devicePixelRatio for resolution-independent bevel & AA width.
uniform float uDpr;

// Sampler 0: auto-bound backdrop texture.
uniform sampler2D uTexture;

out vec4 fragColor;

// Closed-form rounded-rectangle signed distance and exact analytical outward
// unit normal (x = signed distance, yz = unit outward normal).
// Zero finite differences and zero dFdx/dFdy => 360-degree artifact-free arcs.
vec3 sdRoundRectWithGrad(vec2 p, vec2 b, float r) {
  vec2 s = vec2(p.x < 0.0 ? -1.0 : 1.0, p.y < 0.0 ? -1.0 : 1.0);
  vec2 q = abs(p) - b + vec2(r);
  float m = max(q.x, q.y);
  float d;
  vec2 g;
  if (m > 0.0) {
    vec2 mq = max(q, vec2(0.0));
    float l = length(mq);
    d = l - r;
    g = l > 0.0001 ? (mq / l) : vec2(0.70710678, 0.70710678);
  } else {
    d = m - r;
    g = q.x > q.y ? vec2(1.0, 0.0) : vec2(0.0, 1.0);
  }
  return vec3(d, s * g);
}

vec2 pxToUv(vec2 px, vec2 size) {
  vec2 uv = clamp(px / size, vec2(0.001), vec2(0.999));
  #ifdef IMPELLER_TARGET_OPENGLES
  uv.y = 1.0 - uv.y;
  #endif
  return uv;
}

void main() {
  vec2 fragPx = FlutterFragCoord().xy;
  vec2 safeSize = max(uSize, vec2(2.0));
  vec4 bgSample = texture(uTexture, pxToUv(fragPx, safeSize));

  float vis = clamp(uVisibility, 0.0, 1.0);
  if (vis <= 0.001) {
    fragColor = bgSample;
    return;
  }

  vec2 halfSize = max(uRectHalfSize, vec2(1.0));
  float minHalf = min(halfSize.x, halfSize.y);
  float radius = clamp(uRadiusPx, 1.0, minHalf);

  vec2 localP = fragPx - uRectCenter;
  vec3 sdGrad = sdRoundRectWithGrad(localP, halfSize, radius);
  float sd = sdGrad.x;
  vec2 grad2d = sdGrad.yz;

  // Smooth 1.5 physical-pixel analytical silhouette anti-aliasing.
  float mask = 1.0 - smoothstep(-1.1, 0.4, sd);
  if (mask <= 0.001) {
    fragColor = bgSample;
    return;
  }

  float dpr = max(uDpr, 1.0);
  float thickness = max(uThicknessPx, 1.0);
  float innerDist = max(-sd, 0.0);
  float clampedD = min(innerDist, thickness);

  // Quarter-circle dome profile for natural convex liquid-glass curvature.
  float x = thickness - clampedD;
  float height = sqrt(max(0.0, thickness * thickness - x * x));
  float cosSlope = clamp(x / thickness, 0.0, 1.0);
  // Soften grazing angle across the outermost 1.5px AA band to prevent edge
  // sampling spikes on curved arcs.
  cosSlope *= smoothstep(0.0, 1.5, innerDist);
  float sinSlope = sqrt(max(0.0, 1.0 - cosSlope * cosSlope));
  vec3 normal3d = normalize(vec3(grad2d * cosSlope, sinSlope));

  // Physical Snell refraction pointing inward along the curved bezel.
  // Keep optical depth calibrated to thin iOS-style liquid glass so static
  // surfaces stay crisp at the center while bending cleanly along the bezel.
  vec3 incident = vec3(0.0, 0.0, -1.0);
  float eta = 1.0 / max(uRefractiveIndex, 1.0);
  vec3 refractedRay = refract(incident, normal3d, eta);
  float baseHeight = thickness * 2.8;
  float rayLen = (height + baseHeight) / max(0.24, abs(refractedRay.z));
  vec2 displacement = refractedRay.xy * rayLen * vis;

  // RGB chromatic dispersion along the refraction displacement vector.
  vec3 refractRgb;
  float disp = clamp(uChromaticAberration, 0.0, 0.5) * vis;
  if (disp < 0.005) {
    refractRgb = texture(uTexture, pxToUv(fragPx + displacement, safeSize)).rgb;
  } else {
    float spread = disp * 0.48;
    vec2 rPx = fragPx + displacement * (1.0 + spread);
    vec2 gPx = fragPx + displacement;
    vec2 bPx = fragPx + displacement * (1.0 - spread);
    refractRgb = vec3(
      texture(uTexture, pxToUv(rPx, safeSize)).r,
      texture(uTexture, pxToUv(gPx, safeSize)).g,
      texture(uTexture, pxToUv(bPx, safeSize)).b
    );
  }

  // Translucent tint + vibrancy saturation lift.
  vec3 tinted = mix(refractRgb, uGlassColor.rgb, clamp(uGlassColor.a, 0.0, 1.0) * vis);
  float luma = dot(tinted, vec3(0.299, 0.587, 0.114));
  float effSat = mix(1.0, uSaturation, vis);
  vec3 glassRgb = clamp(mix(vec3(luma), tinted, effSat), 0.0, 1.0);

  // Polished iOS-calibrated bevel rim highlight centered ~1.05dp inside the
  // antialiased edge: fades smoothly to 0 right at innerDist == 0 so curved
  // arcs NEVER spark 1px staircase white dots.
  float rimPeakPx = 1.05 * dpr;
  float rimSigmaPx = 1.35 * dpr;
  float rimDist = innerDist - rimPeakPx;
  float rimGauss = exp(-(rimDist * rimDist) / (2.0 * rimSigmaPx * rimSigmaPx));
  float rimOuterGuard = smoothstep(0.0, 1.15 * dpr, innerDist);
  float rimBand = rimGauss * rimOuterGuard;

  // Top-left studio key light + soft bottom-right opposing bounce.
  vec2 lightDir = normalize(vec2(-0.62, -0.78));
  float keyDot = max(0.0, dot(grad2d, lightDir));
  float oppDot = max(0.0, dot(grad2d, -lightDir));
  float dirSpec = (pow(keyDot, 2.3) + pow(oppDot, 2.6) * 0.72) * uLightIntensity;
  float ambRim = uAmbientStrength * 0.58;

  // Subtle internal curved-bevel sheen + gentle top skylight reflection.
  float bevelT = 1.0 - clamp(innerDist / max(thickness * 0.9, 1.0), 0.0, 1.0);
  float bevelSheen = pow(bevelT, 3.0) * (uIsLight > 0.5 ? 0.14 : 0.085);
  float topGlow = clamp(-localP.y / max(halfSize.y, 1.0), 0.0, 1.0);
  float topSheen = pow(topGlow, 2.4) * (uIsLight > 0.5 ? 0.07 : 0.045) * rimOuterGuard;

  // Strictly clamped highlight blend (never extrapolates past 1.0).
  float rimStrength = clamp((dirSpec + ambRim) * rimBand + bevelSheen + topSheen, 0.0, 0.78) * vis;
  vec3 rimColor = mix(
    vec3(1.0),
    clamp(refractRgb * 1.25 + vec3(0.25), 0.0, 1.0),
    0.28
  );
  glassRgb = mix(glassRgb, rimColor, rimStrength);

  // Subtle dark inner depth line on light surfaces for crisp separation.
  float outerKiss = smoothstep(1.6 * dpr, 0.0, innerDist) * rimOuterGuard;
  float edgeHairline = uIsLight > 0.5 ? 0.08 : 0.03;
  glassRgb = mix(glassRgb, vec3(0.0), outerKiss * edgeHairline * vis);

  fragColor = vec4(mix(bgSample.rgb, glassRgb, mask), bgSample.a);
}
