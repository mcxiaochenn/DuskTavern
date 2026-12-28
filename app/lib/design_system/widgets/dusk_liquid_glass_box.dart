import 'dart:math' as math;
import 'dart:ui';

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';

/// Immutable optical parameters for [DuskLiquidGlassBox].
@immutable
class DuskLiquidGlassSettings {
  const DuskLiquidGlassSettings({
    this.glassColor = const Color(0x14FFFFFF),
    this.thickness = 18.0,
    this.blur = 4.0,
    this.refractiveIndex = 1.32,
    this.chromaticAberration = 0.08,
    this.lightIntensity = 0.62,
    this.ambientStrength = 0.16,
    this.saturation = 1.26,
    this.visibility = 1.0,
    this.isLight = false,
  });

  final Color glassColor;

  /// Bevel optical thickness in logical pixels.
  final double thickness;

  /// Background Gaussian blur sigma in logical pixels (`0` skips blur pass).
  final double blur;

  /// Snell refractive index (`1.0` = no bending .. `1.48` = convex magnifier).
  final double refractiveIndex;

  /// RGB chromatic dispersion strength (`0.0..0.42`).
  final double chromaticAberration;

  /// Directional specular bevel highlight gain (`0.0..1.0`).
  final double lightIntensity;

  /// Ambient edge glow intensity (`0.0..0.4`).
  final double ambientStrength;

  /// Chroma saturation multiplier (`1.0..1.4`).
  final double saturation;

  /// Overall visibility / press morph factor (`0.0..1.0`).
  final double visibility;

  /// Whether the active surface belongs to a light theme.
  final bool isLight;

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        other is DuskLiquidGlassSettings &&
            runtimeType == other.runtimeType &&
            glassColor == other.glassColor &&
            thickness == other.thickness &&
            blur == other.blur &&
            refractiveIndex == other.refractiveIndex &&
            chromaticAberration == other.chromaticAberration &&
            lightIntensity == other.lightIntensity &&
            ambientStrength == other.ambientStrength &&
            saturation == other.saturation &&
            visibility == other.visibility &&
            isLight == other.isLight;
  }

  @override
  int get hashCode => Object.hash(
    glassColor,
    thickness,
    blur,
    refractiveIndex,
    chromaticAberration,
    lightIntensity,
    ambientStrength,
    saturation,
    visibility,
    isLight,
  );
}

/// Global one-shot cache for the analytical liquid-glass [FragmentProgram].
abstract final class DuskLiquidShaderCache {
  static const String assetKey = 'shaders/dusk_liquid_glass.frag';

  static FragmentProgram? _program;
  static String? _loadError;
  static Future<FragmentProgram?>? _loadingFuture;

  static FragmentProgram? get program => _program;
  static String? get loadError => _loadError;

  /// Preloads the Impeller liquid glass fragment program once per process.
  static Future<FragmentProgram?> ensureLoaded() {
    if (_program != null) {
      return Future<FragmentProgram?>.value(_program);
    }
    if (!ImageFilter.isShaderFilterSupported) {
      return Future<FragmentProgram?>.value(null);
    }
    return _loadingFuture ??= _loadInternal();
  }

  static Future<FragmentProgram?> _loadInternal() async {
    try {
      final loaded = await FragmentProgram.fromAsset(assetKey);
      _program = loaded;
      _loadError = null;
      return loaded;
    } catch (err) {
      _loadError = err.toString();
      _loadingFuture = null;
      return null;
    }
  }
}

/// Clean-room single-pass analytical SDF liquid-glass surface.
///
/// - When Impeller `ImageFilter.shader` is supported and `fake == false`,
///   renders hardware-accelerated anti-aliased Gaussian backdrop blur followed
///   by `shaders/dusk_liquid_glass.frag` (exact closed-form SDF gradient,
///   zero `dFdx/dFdy`, zero offline geometry texture, zero corner jaggies).
/// - When `fake == true` (balanced quality) or on non-Impeller backends
///   (Windows/Linux Skia, headless tests), falls back cleanly to an
///   anti-aliased frosted highlight glass surface with no shader requirement.
class DuskLiquidGlassBox extends StatefulWidget {
  const DuskLiquidGlassBox({
    super.key,
    required this.settings,
    required this.child,
    this.isPill = false,
    this.borderRadius = 18.0,
    this.fake = false,
  });

  final DuskLiquidGlassSettings settings;
  final Widget child;
  final bool isPill;
  final double borderRadius;
  final bool fake;

  @override
  State<DuskLiquidGlassBox> createState() => _DuskLiquidGlassBoxState();
}

class _DuskLiquidGlassBoxState extends State<DuskLiquidGlassBox> {
  FragmentShader? _shader;
  bool _loading = false;

  bool get _canUseRealShader =>
      !widget.fake && ImageFilter.isShaderFilterSupported;

  @override
  void initState() {
    super.initState();
    _syncShader();
  }

  @override
  void didUpdateWidget(covariant DuskLiquidGlassBox oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.fake != widget.fake) {
      _syncShader();
    }
  }

  @override
  void dispose() {
    _shader?.dispose();
    _shader = null;
    super.dispose();
  }

  void _syncShader() {
    if (!_canUseRealShader) {
      _shader?.dispose();
      _shader = null;
      return;
    }
    if (_shader != null) return;

    final cached = DuskLiquidShaderCache.program;
    if (cached != null) {
      _shader = cached.fragmentShader();
      return;
    }
    if (_loading) return;
    _loading = true;
    DuskLiquidShaderCache.ensureLoaded().then((program) {
      _loading = false;
      if (!mounted || !_canUseRealShader || program == null) return;
      if (_shader == null) {
        setState(() {
          _shader = program.fragmentShader();
        });
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    final shader = _canUseRealShader ? _shader : null;
    if (shader == null) {
      return _DuskFallbackLiquidGlass(
        settings: widget.settings,
        isPill: widget.isPill,
        borderRadius: widget.borderRadius,
        child: widget.child,
      );
    }

    final dpr = MediaQuery.devicePixelRatioOf(context);
    return _DuskLiquidShaderRenderWidget(
      shader: shader,
      settings: widget.settings,
      isPill: widget.isPill,
      borderRadius: widget.borderRadius,
      devicePixelRatio: dpr,
      child: ClipRRect(
        borderRadius: BorderRadius.circular(
          widget.isPill ? 999.0 : widget.borderRadius,
        ),
        clipBehavior: Clip.antiAlias,
        child: widget.child,
      ),
    );
  }
}

class _DuskFallbackLiquidGlass extends StatelessWidget {
  const _DuskFallbackLiquidGlass({
    required this.settings,
    required this.isPill,
    required this.borderRadius,
    required this.child,
  });

  final DuskLiquidGlassSettings settings;
  final bool isPill;
  final double borderRadius;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final vis = settings.visibility.clamp(0.0, 1.0);
    final radius = BorderRadius.circular(isPill ? 999.0 : borderRadius);
    final borderShape =
        isPill
            ? StadiumBorder(
              side: BorderSide(
                color: Colors.white.withValues(
                  alpha: (settings.isLight ? 0.65 : 0.30) * vis,
                ),
                width: 1.0,
                strokeAlign: BorderSide.strokeAlignInside,
              ),
            )
            : RoundedRectangleBorder(
              borderRadius: BorderRadius.circular(borderRadius),
              side: BorderSide(
                color: Colors.white.withValues(
                  alpha: (settings.isLight ? 0.65 : 0.30) * vis,
                ),
                width: 1.0,
                strokeAlign: BorderSide.strokeAlignInside,
              ),
            );

    final baseFill = settings.glassColor.withValues(
      alpha: (settings.glassColor.a * 1.45).clamp(0.0, 0.65) * vis,
    );
    final surface = DecoratedBox(
      decoration: ShapeDecoration(
        shape: borderShape,
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: <Color>[
            Color.alphaBlend(
              Colors.white.withValues(
                alpha: (settings.isLight ? 0.30 : 0.16) * vis,
              ),
              baseFill,
            ),
            baseFill,
            Color.alphaBlend(
              Colors.white.withValues(
                alpha: (settings.isLight ? 0.12 : 0.08) * vis,
              ),
              baseFill,
            ),
          ],
          stops: const <double>[0.0, 0.5, 1.0],
        ),
      ),
      child: child,
    );

    final blurSigma = settings.blur * vis;
    return ClipRRect(
      borderRadius: radius,
      clipBehavior: Clip.antiAlias,
      child:
          blurSigma > 0.05
              ? BackdropFilter(
                filter: ImageFilter.blur(
                  sigmaX: blurSigma,
                  sigmaY: blurSigma,
                  tileMode: TileMode.mirror,
                ),
                child: surface,
              )
              : surface,
    );
  }
}

class _DuskLiquidShaderRenderWidget extends SingleChildRenderObjectWidget {
  const _DuskLiquidShaderRenderWidget({
    required this.shader,
    required this.settings,
    required this.isPill,
    required this.borderRadius,
    required this.devicePixelRatio,
    required super.child,
  });

  final FragmentShader shader;
  final DuskLiquidGlassSettings settings;
  final bool isPill;
  final double borderRadius;
  final double devicePixelRatio;

  @override
  RenderObject createRenderObject(BuildContext context) {
    return _RenderDuskLiquidGlass(
      shader: shader,
      settings: settings,
      isPill: isPill,
      borderRadius: borderRadius,
      devicePixelRatio: devicePixelRatio,
    );
  }

  @override
  void updateRenderObject(
    BuildContext context,
    _RenderDuskLiquidGlass renderObject,
  ) {
    renderObject
      ..shader = shader
      ..settings = settings
      ..isPill = isPill
      ..borderRadius = borderRadius
      ..devicePixelRatio = devicePixelRatio;
  }
}

class _RenderDuskLiquidGlass extends RenderProxyBox {
  _RenderDuskLiquidGlass({
    required FragmentShader shader,
    required DuskLiquidGlassSettings settings,
    required bool isPill,
    required double borderRadius,
    required double devicePixelRatio,
  }) : _shader = shader,
       _settings = settings,
       _isPill = isPill,
       _borderRadius = borderRadius,
       _devicePixelRatio = devicePixelRatio;

  FragmentShader _shader;
  set shader(FragmentShader value) {
    if (identical(_shader, value)) return;
    _shader = value;
    markNeedsPaint();
  }

  DuskLiquidGlassSettings _settings;
  set settings(DuskLiquidGlassSettings value) {
    if (_settings == value) return;
    _settings = value;
    markNeedsPaint();
  }

  bool _isPill;
  set isPill(bool value) {
    if (_isPill == value) return;
    _isPill = value;
    markNeedsPaint();
  }

  double _borderRadius;
  set borderRadius(double value) {
    if (_borderRadius == value) return;
    _borderRadius = value;
    markNeedsPaint();
  }

  double _devicePixelRatio;
  set devicePixelRatio(double value) {
    if (_devicePixelRatio == value) return;
    _devicePixelRatio = value;
    markNeedsPaint();
  }

  final LayerHandle<ClipRRectLayer> _blurClipHandle =
      LayerHandle<ClipRRectLayer>();
  final LayerHandle<BackdropFilterLayer> _blurLayerHandle =
      LayerHandle<BackdropFilterLayer>();
  final LayerHandle<ClipRectLayer> _shaderClipHandle =
      LayerHandle<ClipRectLayer>();
  final LayerHandle<BackdropFilterLayer> _shaderLayerHandle =
      LayerHandle<BackdropFilterLayer>();
  final LayerHandle<_TransformObserverLayer> _trackingHandle =
      LayerHandle<_TransformObserverLayer>();

  @override
  bool get alwaysNeedsCompositing => true;

  @override
  void paint(PaintingContext context, Offset offset) {
    if (size.isEmpty) {
      super.paint(context, offset);
      return;
    }

    // Track ancestor transform changes (e.g., scrolling or spring bar motion)
    // so screen-space SDF uniforms stay locked without rebuilding textures.
    final tracker =
        (_trackingHandle.layer ??= _TransformObserverLayer())
          ..renderObject = this
          ..onTransformChanged = () {
            if (attached) {
              markNeedsPaint();
            }
          };
    context.pushLayer(tracker, (context, offset) {}, offset);

    final toScreen = getTransformTo(null);
    final screenLogical = MatrixUtils.transformRect(
      toScreen,
      Offset.zero & size,
    );
    final dpr = _devicePixelRatio;
    final rectPx = Rect.fromLTRB(
      screenLogical.left * dpr,
      screenLogical.top * dpr,
      screenLogical.right * dpr,
      screenLogical.bottom * dpr,
    );

    final halfW = math.max(1.0, rectPx.width * 0.5);
    final halfH = math.max(1.0, rectPx.height * 0.5);
    final minHalf = math.min(halfW, halfH);
    final scaleX = rectPx.width / math.max(1.0, size.width * dpr);
    final scaleY = rectPx.height / math.max(1.0, size.height * dpr);
    final scaleAvg = (scaleX + scaleY) * 0.5;
    final radiusPx =
        _isPill ? minHalf : math.min(_borderRadius * dpr * scaleAvg, minHalf);
    final localRadius =
        _isPill
            ? math.min(size.width, size.height) * 0.5
            : math.min(_borderRadius, math.min(size.width, size.height) * 0.5);

    final s = _settings;
    final color = s.glassColor;
    // Uniform indices 0..1 are auto-populated by Impeller with backdrop uSize.
    _shader
      ..setFloat(2, rectPx.center.dx)
      ..setFloat(3, rectPx.center.dy)
      ..setFloat(4, halfW)
      ..setFloat(5, halfH)
      ..setFloat(6, radiusPx)
      ..setFloat(7, s.thickness * dpr * scaleAvg)
      ..setFloat(8, s.refractiveIndex)
      ..setFloat(9, s.chromaticAberration)
      ..setFloat(10, s.lightIntensity)
      ..setFloat(11, s.ambientStrength)
      ..setFloat(12, s.saturation)
      ..setFloat(13, s.visibility.clamp(0.0, 1.0))
      ..setFloat(14, color.r)
      ..setFloat(15, color.g)
      ..setFloat(16, color.b)
      ..setFloat(17, color.a)
      ..setFloat(18, s.isLight ? 1.0 : 0.0)
      ..setFloat(19, dpr);

    final localRect = Offset.zero & size;
    final blurSigma = s.blur * s.visibility.clamp(0.0, 1.0);
    if (blurSigma > 0.05) {
      final blurRRect = RRect.fromRectAndRadius(
        localRect,
        Radius.circular(localRadius),
      );
      final blurLayer =
          (_blurLayerHandle.layer ??= BackdropFilterLayer())
            ..filter = ImageFilter.blur(
              sigmaX: blurSigma,
              sigmaY: blurSigma,
              tileMode: TileMode.mirror,
            );
      _blurClipHandle.layer = context.pushClipRRect(
        needsCompositing,
        offset,
        localRect,
        blurRRect,
        (context, offset) {
          context.pushLayer(blurLayer, (context, offset) {}, offset);
        },
        clipBehavior: Clip.antiAlias,
        oldLayer: _blurClipHandle.layer,
      );
    } else {
      _blurClipHandle.layer = null;
      _blurLayerHandle.layer = null;
    }

    final shaderLayer =
        (_shaderLayerHandle.layer ??= BackdropFilterLayer())
          ..filter = ImageFilter.shader(_shader);

    _shaderClipHandle.layer = context.pushClipRect(
      needsCompositing,
      offset,
      localRect.inflate(2.0),
      (context, offset) {
        context.pushLayer(shaderLayer, super.paint, offset);
      },
      clipBehavior: Clip.hardEdge,
      oldLayer: _shaderClipHandle.layer,
    );
  }

  @override
  void dispose() {
    _blurClipHandle.layer = null;
    _blurLayerHandle.layer = null;
    _shaderClipHandle.layer = null;
    _shaderLayerHandle.layer = null;
    _trackingHandle.layer = null;
    super.dispose();
  }
}

class _TransformObserverLayer extends OffsetLayer {
  RenderObject? renderObject;
  VoidCallback? onTransformChanged;
  Matrix4? _lastTransform;

  @override
  bool get alwaysNeedsAddToScene => true;

  @override
  void addToScene(SceneBuilder builder) {
    final current = renderObject?.getTransformTo(null);
    if (current != null && !MatrixUtils.matrixEquals(current, _lastTransform)) {
      _lastTransform = current.clone();
      onTransformChanged?.call();
    }
  }
}
