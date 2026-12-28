import 'dart:ui';

import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

const String kAppearanceGlassStyleKey = 'appearance.glass_style';
const String kAppearanceGlassOpacityKey = 'appearance.glass_opacity';
const String kAppearanceGlassBlurStrengthKey = 'appearance.glass_blur_strength';
const String kAppearanceGlassRefractionKey = 'appearance.glass_refraction';

/// Glass material style (`frosted` standard blur vs `liquid` specular/refractive).
enum GlassStyle { frosted, liquid }

@immutable
class GlassSettings {
  const GlassSettings({
    this.style = GlassStyle.frosted,
    this.quality = GlassQuality.full,
    this.opacity = 0.5,
    this.blurStrength = 0.5,
    this.refraction = 0.65,
  });

  final GlassStyle style;
  final GlassQuality quality;

  /// Translucency slider (`0.0` = mostly opaque `0.95`, `1.0` = airy `0.35`).
  final double opacity;

  /// Interpolates blur radius inside the allowed band for [quality].
  final double blurStrength;

  /// Refraction & chromatic aberration strength (used by `GlassStyle.liquid`).
  final double refraction;

  GlassSettings copyWith({
    GlassStyle? style,
    GlassQuality? quality,
    double? opacity,
    double? blurStrength,
    double? refraction,
  }) {
    return GlassSettings(
      style: style ?? this.style,
      quality: quality ?? this.quality,
      opacity: (opacity ?? this.opacity).clamp(0.0, 1.0),
      blurStrength: (blurStrength ?? this.blurStrength).clamp(0.0, 1.0),
      refraction: (refraction ?? this.refraction).clamp(0.0, 1.0),
    );
  }

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        other is GlassSettings &&
            runtimeType == other.runtimeType &&
            style == other.style &&
            quality == other.quality &&
            opacity == other.opacity &&
            blurStrength == other.blurStrength &&
            refraction == other.refraction;
  }

  @override
  int get hashCode =>
      Object.hash(style, quality, opacity, blurStrength, refraction);
}

class GlassSettingsNotifier extends Notifier<GlassSettings> {
  @override
  GlassSettings build() {
    final prefs = ref.watch(sharedPreferencesProvider);
    if (prefs == null) {
      return const GlassSettings();
    }
    return GlassSettings(
      style: _parseStyle(prefs.getString(kAppearanceGlassStyleKey)),
      quality: _parseQuality(prefs.getString(kAppearanceGlassQualityKey)),
      opacity: (prefs.getDouble(kAppearanceGlassOpacityKey) ?? 0.5).clamp(
        0.0,
        1.0,
      ),
      blurStrength: (prefs.getDouble(kAppearanceGlassBlurStrengthKey) ?? 0.5)
          .clamp(0.0, 1.0),
      refraction: (prefs.getDouble(kAppearanceGlassRefractionKey) ?? 0.65)
          .clamp(0.0, 1.0),
    );
  }

  Future<void> setStyle(GlassStyle style) async {
    if (state.style == style) return;
    state = state.copyWith(style: style);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kAppearanceGlassStyleKey, style.name);
    recordClientAuditLog(
      ref,
      category: 'appearance',
      action: 'update_glass_style',
      summary: '切换玻璃风格为「${style == GlassStyle.liquid ? '液态玻璃' : '毛玻璃'}」',
      changedFields: const <String>['glass_style'],
    );
  }

  Future<void> setQuality(GlassQuality quality) async {
    if (state.quality == quality) return;
    state = state.copyWith(quality: quality);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kAppearanceGlassQualityKey, quality.name);
  }

  Future<void> setOpacity(double value) async {
    final clamped = value.clamp(0.0, 1.0);
    state = state.copyWith(opacity: clamped);
    await ref
        .read(sharedPreferencesProvider)
        ?.setDouble(kAppearanceGlassOpacityKey, clamped);
  }

  Future<void> setBlurStrength(double value) async {
    final clamped = value.clamp(0.0, 1.0);
    state = state.copyWith(blurStrength: clamped);
    await ref
        .read(sharedPreferencesProvider)
        ?.setDouble(kAppearanceGlassBlurStrengthKey, clamped);
  }

  Future<void> setRefraction(double value) async {
    final clamped = value.clamp(0.0, 1.0);
    state = state.copyWith(refraction: clamped);
    await ref
        .read(sharedPreferencesProvider)
        ?.setDouble(kAppearanceGlassRefractionKey, clamped);
  }

  static GlassStyle _parseStyle(String? raw) {
    for (final s in GlassStyle.values) {
      if (s.name == raw) return s;
    }
    return GlassStyle.frosted;
  }

  static GlassQuality _parseQuality(String? raw) {
    for (final q in GlassQuality.values) {
      if (q.name == raw) return q;
    }
    return GlassQuality.full;
  }
}

final glassSettingsProvider =
    NotifierProvider<GlassSettingsNotifier, GlassSettings>(
      GlassSettingsNotifier.new,
    );

/// Runtime status of the Impeller liquid glass shader backend.
@immutable
class LiquidGlassBackendState {
  const LiquidGlassBackendState({
    required this.shaderFilterSupported,
    this.program,
    this.loadError,
  });

  final bool shaderFilterSupported;
  final FragmentProgram? program;
  final String? loadError;

  bool get shaderReady => shaderFilterSupported && program != null;
}

/// Asynchronously loads `shaders/dusk_liquid_glass.frag` on Impeller platforms
/// and exposes diagnostic status for the Glass Settings & Glass Lab screens.
class LiquidGlassBackendNotifier
    extends AsyncNotifier<LiquidGlassBackendState> {
  @override
  Future<LiquidGlassBackendState> build() async {
    final supported = ImageFilter.isShaderFilterSupported;
    if (!supported) {
      return const LiquidGlassBackendState(shaderFilterSupported: false);
    }
    try {
      final program = await FragmentProgram.fromAsset(
        'shaders/dusk_liquid_glass.frag',
      );
      return LiquidGlassBackendState(
        shaderFilterSupported: true,
        program: program,
      );
    } catch (error) {
      return LiquidGlassBackendState(
        shaderFilterSupported: true,
        loadError: error.toString(),
      );
    }
  }
}

final liquidGlassBackendProvider =
    AsyncNotifierProvider<LiquidGlassBackendNotifier, LiquidGlassBackendState>(
      LiquidGlassBackendNotifier.new,
    );

/// Compatibility provider yielding the compiled [FragmentProgram], or `null`
/// on non-Impeller backends and unit tests.
final liquidGlassProgramProvider = Provider<AsyncValue<FragmentProgram?>>((
  ref,
) {
  final backend = ref.watch(liquidGlassBackendProvider);
  return backend.whenData((state) => state.program);
});
