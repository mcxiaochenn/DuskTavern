import 'dart:math' as math;

import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/design_system/motion/dusk_tab_physics.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_count_badge.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_scope.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_liquid_glass_box.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart';

/// Fixed pill height ensuring crisp 1:1 half-height capsule curvature and
/// concentric protrusion geometry (`62dp` bar, `54dp` track, `4dp` inset).
const double _kTabBarHeight = 62.0;

/// Descriptor for a single destination in [DuskLiquidTabBar].
@immutable
class DuskTabDestination {
  const DuskTabDestination({
    required this.label,
    required this.icon,
    required this.selectedIcon,
    required this.keyName,
    this.showBadge = false,
    this.badgeCount = 0,
  });

  final String label;
  final IconData icon;
  final IconData selectedIcon;
  final String keyName;
  final bool showBadge;

  /// Pending item count rendered as a numeric badge when greater than zero.
  final int badgeCount;
}

/// Floating pill glass navigation bar powered by a single-ticker closed-form
/// harmonic spring physics engine ([DuskTabPhysicsEngine]):
///
/// - **0ms press response**: touching any tab immediately inflates a concentric
///   protruding liquid-glass droplet (`+9dp` uniform protrusion), pops the
///   whole bar capsule (`+3.6%`), and illuminates an internal finger-tracking
///   highlight.
/// - **Damped scrubbing & jelly deformation**: dragging past `4dp` smoothly
///   absorbs off-center touch bias into damped spring tracking with hyperbolic-
///   tangent edge rubber-banding, whole-bar traction shift, and low-damping
///   velocity-driven squash-and-stretch (`ζ = 0.24`).
/// - **Release handoff**: tapping a distant tab or flinging across slots keeps
///   the liquid droplet inflated as it glides across and shrinks cleanly upon
///   arrival with a crisp jelly rebound.
/// - **Zero idle overhead**: once all spring channels converge, the `Ticker`
///   stops completely and the protruding lens unmounts, leaving a single
///   anti-aliased glass layer.
class DuskLiquidTabBar extends StatefulWidget {
  const DuskLiquidTabBar({
    super.key,
    required this.destinations,
    required this.currentIndex,
    required this.quality,
    required this.isLight,
    required this.onSelect,
  });

  final List<DuskTabDestination> destinations;
  final int currentIndex;
  final GlassQuality quality;
  final bool isLight;
  final ValueChanged<int> onSelect;

  @override
  State<DuskLiquidTabBar> createState() => _DuskLiquidTabBarState();
}

class _DuskLiquidTabBarState extends State<DuskLiquidTabBar>
    with SingleTickerProviderStateMixin {
  late final DuskTabPhysicsEngine _engine;
  late final Ticker _ticker;
  final DuskTabDragTracker _dragTracker = DuskTabDragTracker();
  final GlobalKey _gestureSurfaceKey = GlobalKey();

  Duration? _lastTickElapsed;
  double _lastBarWidth = 0.0;
  int _hoverIndex = 0;
  int _pressInitialTab = 0;
  bool _hasMovedBeyondSlop = false;

  @override
  void initState() {
    super.initState();
    _hoverIndex = widget.currentIndex;
    _engine = DuskTabPhysicsEngine(
      initialIndex: widget.currentIndex.toDouble(),
      lastIndex: math.max(0, widget.destinations.length - 1).toDouble(),
    );
    _ticker = createTicker(_onTick);
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _syncReduceMotion();
  }

  @override
  void didUpdateWidget(covariant DuskLiquidTabBar oldWidget) {
    super.didUpdateWidget(oldWidget);
    final newLast = math.max(0, widget.destinations.length - 1).toDouble();
    _engine.lastIndex = newLast;
    _syncReduceMotion();

    if (!_engine.held && oldWidget.currentIndex != widget.currentIndex) {
      _hoverIndex = widget.currentIndex;
      if (_engine.target.round() != widget.currentIndex) {
        _engine.slideTo(widget.currentIndex.toDouble());
        _ensureTickerRunning();
      }
    }
  }

  @override
  void dispose() {
    _ticker.dispose();
    _engine.dispose();
    super.dispose();
  }

  void _syncReduceMotion() {
    final disable = MediaQuery.maybeOf(context)?.disableAnimations ?? false;
    _engine.reduceMotion = disable;
    if (disable && _ticker.isActive) {
      _ticker.stop();
      _lastTickElapsed = null;
    }
  }

  void _ensureTickerRunning() {
    if (_engine.reduceMotion) return;
    if (!_ticker.isActive) {
      _lastTickElapsed = null;
      _ticker.start();
    }
  }

  void _onTick(Duration elapsed) {
    final dt =
        _lastTickElapsed == null
            ? 1.0 / 60.0
            : (elapsed - _lastTickElapsed!).inMicroseconds / 1e6;
    _lastTickElapsed = elapsed;
    final active = _engine.stepFrame(dt);
    if (!active) {
      _ticker.stop();
      _lastTickElapsed = null;
    }
  }

  Offset? _globalToLocal(Offset globalPosition) {
    final renderBox =
        _gestureSurfaceKey.currentContext?.findRenderObject() as RenderBox?;
    if (renderBox == null || !renderBox.hasSize) return null;
    return renderBox.globalToLocal(globalPosition);
  }

  double _rawIndexAt(double localX, double barWidth) {
    final count = widget.destinations.length;
    if (count <= 1) return 0.0;
    final trackWidth = math.max(1.0, barWidth - kTabBarTrackInset * 2);
    final slotWidth = trackWidth / count;
    return (localX - kTabBarTrackInset) / slotWidth - 0.5;
  }

  void _handlePointerDown(Offset globalPosition) {
    final local = _globalToLocal(globalPosition);
    if (local == null || _lastBarWidth <= 0) return;
    final count = widget.destinations.length;
    if (count <= 0) return;

    _hasMovedBeyondSlop = false;
    final initialTab = _dragTracker.onDown(
      local.dx,
      count,
      (x) => _rawIndexAt(x, _lastBarWidth),
    );
    _pressInitialTab = initialTab;
    _hoverIndex = initialTab;

    _engine.press(initialTab.toDouble(), local.dx);
    _ensureTickerRunning();
    HapticFeedback.lightImpact();
  }

  void _handlePointerMove(Offset globalPosition) {
    if (!_engine.held) return;
    final local = _globalToLocal(globalPosition);
    if (local == null || _lastBarWidth <= 0) return;
    final count = widget.destinations.length;
    if (count <= 0) return;

    final moved = _dragTracker.onMove(
      local.dx,
      (x) => _rawIndexAt(x, _lastBarWidth),
    );
    if (!moved) return;
    _hasMovedBeyondSlop = true;

    _engine.drag(
      _dragTracker.currentIndex,
      _dragTracker.effectiveDragDx(local.dx),
      local.dx,
    );
    _ensureTickerRunning();

    final nextHover = _engine.target.round().clamp(0, count - 1);
    if (nextHover != _hoverIndex) {
      _hoverIndex = nextHover;
      HapticFeedback.selectionClick();
    }
  }

  void _handlePointerUp(Offset globalPosition, double velocityPxPerSec) {
    if (!_engine.held) return;
    final count = widget.destinations.length;
    if (count <= 0) {
      _engine.release(0);
      _ensureTickerRunning();
      return;
    }

    final local = _globalToLocal(globalPosition);
    final trackWidth = math.max(1.0, _lastBarWidth - kTabBarTrackInset * 2);
    final slotWidth = trackWidth / count;
    final velocityInSlots = slotWidth > 0 ? velocityPxPerSec / slotWidth : 0.0;

    int targetIndex;
    bool shouldSelect = true;
    if (!_hasMovedBeyondSlop) {
      // Quick tap: allow forgiving vertical hit slop and resolve to the tapped
      // tab cell immediately on first touch.
      final inVerticalBounds =
          local == null ||
          (local.dy >= -_kTabBarHeight * 0.6 &&
              local.dy <= _kTabBarHeight * 1.6);
      if (inVerticalBounds) {
        targetIndex = _pressInitialTab.clamp(0, count - 1);
      } else {
        targetIndex = widget.currentIndex.clamp(0, count - 1);
        shouldSelect = false;
      }
    } else {
      // Scrub / fling release: blend a subtle fling projection so quick flicks
      // feel effortless while slow drags snap cleanly to the nearest tab.
      final projected = _engine.target + velocityInSlots * 0.045;
      targetIndex = projected.round().clamp(0, count - 1);
    }

    _hoverIndex = targetIndex;
    _dragTracker.reset();
    _engine.release(
      targetIndex.toDouble(),
      velocityInSlots: _hasMovedBeyondSlop ? velocityInSlots : null,
    );
    _ensureTickerRunning();

    if (shouldSelect) {
      if (!_hasMovedBeyondSlop && targetIndex != widget.currentIndex) {
        HapticFeedback.selectionClick();
      }
      widget.onSelect(targetIndex);
    }
  }

  void _handlePointerCancel() {
    if (!_engine.held) return;
    _dragTracker.reset();
    _hoverIndex = widget.currentIndex;
    _engine.release(widget.currentIndex.toDouble());
    _ensureTickerRunning();
  }

  void _handleSemanticTap(int index) {
    _hoverIndex = index;
    _engine.slideTo(index.toDouble());
    _ensureTickerRunning();
    HapticFeedback.selectionClick();
    widget.onSelect(index);
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final uiStyle = DuskUiStyleTheme.of(context);
    final glassScope = DuskGlassScope.settingsOf(
      context,
      fallbackQuality: widget.quality,
    );
    final disableAnimations =
        MediaQuery.maybeOf(context)?.disableAnimations ?? false;
    final effectiveQuality =
        disableAnimations ? GlassQuality.lowOverhead : widget.quality;
    final useRealLiquidLens =
        glassScope.style == GlassStyle.liquid &&
        effectiveQuality == GlassQuality.full;

    final activeForeground =
        widget.isLight ? colors.brandPrimaryDeep : colors.brandPrimary;
    final restPillFill =
        widget.isLight
            ? Color.alphaBlend(
              colors.brandPrimary.withValues(alpha: 0.14),
              colors.surfaceBase.withValues(alpha: 0.72),
            )
            : Colors.white.withValues(alpha: 0.14);
    final count = widget.destinations.length;

    return SizedBox(
      width: double.infinity,
      height: _kTabBarHeight,
      child: LayoutBuilder(
        builder: (context, constraints) {
          final totalWidth = constraints.maxWidth;
          final trackWidth = math.max(0.0, totalWidth - kTabBarTrackInset * 2);
          final slotWidth = count > 0 ? trackWidth / count : 0.0;
          final innerHeight = _kTabBarHeight - kTabBarTrackInset * 2;

          _lastBarWidth = totalWidth;
          if (slotWidth > 1.0) {
            _engine.unitDp = slotWidth;
          }

          return RawGestureDetector(
            key: _gestureSurfaceKey,
            behavior: HitTestBehavior.opaque,
            gestures: <Type, GestureRecognizerFactory>{
              _TabBarScrubGestureRecognizer:
                  GestureRecognizerFactoryWithHandlers<
                    _TabBarScrubGestureRecognizer
                  >(() => _TabBarScrubGestureRecognizer(debugOwner: this), (
                    _TabBarScrubGestureRecognizer instance,
                  ) {
                    instance
                      ..onDown = _handlePointerDown
                      ..onMove = _handlePointerMove
                      ..onUp = _handlePointerUp
                      ..onCancel = _handlePointerCancel;
                  }),
            },
            child: AnimatedBuilder(
              animation: _engine,
              builder: (context, _) {
                final pos = _engine.value;
                final maxIdx = math.max(0, count - 1).toDouble();
                final clampedPos = pos.clamp(0.0, maxIdx);
                final press = _engine.pressProgress.clamp(0.0, 1.0);
                final growX = _engine.growX.clamp(0.0, 1.3);
                final growY = _engine.growY.clamp(0.0, 1.3);
                final stretch = _engine.stretch;
                final lensActive = _engine.isLensActive;

                final barShift = _engine.barShift;
                final barScaleX = _engine.barScaleX;
                final barScaleY = _engine.barScaleY;

                final restOpacity = (1.0 - press * 1.15).clamp(0.0, 1.0);
                final restScaleX = lensStretchScaleX(stretch * 0.72);
                final restScaleY = lensStretchScaleY(stretch * 0.72);

                final lensWidth = slotWidth + kLensGrowX * 2.0 * growX;
                final lensHeight = innerHeight + kLensGrowY * 2.0 * growY;
                final lensCenterX = kTabBarTrackInset + (pos + 0.5) * slotWidth;
                final lensLeft = lensCenterX - lensWidth / 2.0;
                final lensTop = (_kTabBarHeight - lensHeight) / 2.0;
                final lensScaleX = lensStretchScaleX(stretch);
                final lensScaleY = lensStretchScaleY(stretch);

                final glowProgress = _engine.glowProgress.clamp(0.0, 1.0);

                return Transform(
                  alignment: Alignment.center,
                  transform: Matrix4.translationValues(barShift, 0.0, 0.0)
                    ..scaleByDouble(barScaleX, barScaleY, 1.0, 1.0),
                  child: Stack(
                    clipBehavior: Clip.none,
                    children: <Widget>[
                      // 1. Base floating pill glass capsule (zero corner jaggies).
                      Positioned.fill(
                        child: DuskGlassSurface(
                          tier: GlassTier.standard,
                          quality: widget.quality,
                          isPill: true,
                          padding: const EdgeInsets.all(kTabBarTrackInset),
                          child: Stack(
                            clipBehavior: Clip.none,
                            children: <Widget>[
                              // 1b. Finger-tracking internal radial glow.
                              if (glowProgress > 0.005)
                                Positioned.fill(
                                  child: IgnorePointer(
                                    child: _TabBarInteractiveGlow(
                                      centerX:
                                          _engine.glowX - kTabBarTrackInset,
                                      progress: glowProgress,
                                      scale: _engine.glowScale,
                                      isLight: widget.isLight,
                                      accentColor: colors.brandPrimary,
                                    ),
                                  ),
                                ),
                              // 2. Resting inset capsule (cross-fades with lens).
                              if (restOpacity > 0.01 && slotWidth > 0)
                                Positioned(
                                  left: clampedPos * slotWidth,
                                  top: 0,
                                  bottom: 0,
                                  width: slotWidth,
                                  child: IgnorePointer(
                                    child: Opacity(
                                      opacity: restOpacity,
                                      child: Transform.scale(
                                        scaleX: restScaleX,
                                        scaleY: restScaleY,
                                        child: _RestingIndicatorPill(
                                          fillColor: restPillFill,
                                          borderColor:
                                              widget.isLight
                                                  ? colors.borderSubtle
                                                  : Colors.white.withValues(
                                                    alpha: 0.12,
                                                  ),
                                          isMochi: uiStyle.isMochi,
                                        ),
                                      ),
                                    ),
                                  ),
                                ),
                              // 3. Foreground tab items with localized focus zoom.
                              Row(
                                children: <Widget>[
                                  for (var i = 0; i < count; i++)
                                    Expanded(
                                      child: _LiquidTabItem(
                                        spec: widget.destinations[i],
                                        selected:
                                            _engine.held
                                                ? i == _hoverIndex
                                                : i == widget.currentIndex,
                                        focus: _engine.selectedness(i),
                                        pressProgress: press,
                                        activeForeground: activeForeground,
                                        inactiveForeground:
                                            colors.textSecondary,
                                        onSemanticTap:
                                            () => _handleSemanticTap(i),
                                      ),
                                    ),
                                ],
                              ),
                            ],
                          ),
                        ),
                      ),
                      // 4. Concentric protruding liquid-glass magnifier lens.
                      if (lensActive && slotWidth > 0)
                        Positioned(
                          left: lensLeft,
                          top: lensTop,
                          width: lensWidth,
                          height: lensHeight,
                          child: IgnorePointer(
                            child: Transform.scale(
                              scaleX: lensScaleX,
                              scaleY: lensScaleY,
                              alignment: Alignment.center,
                              child: _ProtrudingLiquidLens(
                                key: const Key('tab_bar_liquid_lens'),
                                useRealLiquidGlass: useRealLiquidLens,
                                refraction: glassScope.refraction,
                                visibility: press,
                                isLight: widget.isLight,
                                accentColor: colors.brandPrimary,
                                shadowColor: colors.glassShadow,
                              ),
                            ),
                          ),
                        ),
                    ],
                  ),
                );
              },
            ),
          );
        },
      ),
    );
  }
}

/// Immediate 0ms single-pointer recognizer for the floating tab bar.
///
/// Fires [onDown] on the first pointer-down frame (no 500ms long-press delay),
/// claims the gesture arena as soon as horizontal motion exceeds [kTabDragSlop],
/// yields cleanly to upward/downward vertical swipes (e.g. system gesture bar),
/// and resolves taps immediately on pointer-up.
class _TabBarScrubGestureRecognizer extends OneSequenceGestureRecognizer {
  _TabBarScrubGestureRecognizer({super.debugOwner});

  void Function(Offset globalPosition)? onDown;
  void Function(Offset globalPosition)? onMove;
  void Function(Offset globalPosition, double velocityPxPerSec)? onUp;
  VoidCallback? onCancel;

  int? _activePointer;
  Offset _downGlobal = Offset.zero;
  bool _accepted = false;
  bool _dispatchedEnd = false;
  VelocityTracker? _velocityTracker;

  @override
  String get debugDescription => 'dusk_tab_bar_scrub';

  @override
  void addAllowedPointer(PointerDownEvent event) {
    if (_activePointer != null) {
      return;
    }
    _activePointer = event.pointer;
    _downGlobal = event.position;
    _accepted = false;
    _dispatchedEnd = false;
    _velocityTracker = VelocityTracker.withKind(event.kind)
      ..addPosition(event.timeStamp, event.position);
    startTrackingPointer(event.pointer, event.transform);
    onDown?.call(event.position);
  }

  @override
  void handleEvent(PointerEvent event) {
    if (event.pointer != _activePointer) return;

    if (event is PointerMoveEvent) {
      _velocityTracker?.addPosition(event.timeStamp, event.position);
      final delta = event.position - _downGlobal;

      if (!_accepted) {
        if (delta.dy.abs() > 18.0 && delta.dy.abs() > delta.dx.abs() * 1.5) {
          _abortAndReject(event.pointer);
          return;
        }
        if (delta.dx.abs() > kTabDragSlop) {
          _accepted = true;
          resolve(GestureDisposition.accepted);
        }
      }

      onMove?.call(event.position);
    } else if (event is PointerUpEvent) {
      final velocity =
          _velocityTracker?.getVelocity().pixelsPerSecond.dx ?? 0.0;
      final pointer = event.pointer;
      if (!_accepted) {
        _accepted = true;
        resolve(GestureDisposition.accepted);
      }
      _finishTracking(pointer);
      if (!_dispatchedEnd) {
        _dispatchedEnd = true;
        onUp?.call(event.position, velocity);
      }
    } else if (event is PointerCancelEvent) {
      _abortAndReject(event.pointer);
    }
  }

  void _abortAndReject(int pointer) {
    resolve(GestureDisposition.rejected);
    _finishTracking(pointer);
    if (!_dispatchedEnd) {
      _dispatchedEnd = true;
      onCancel?.call();
    }
  }

  void _finishTracking(int pointer) {
    stopTrackingPointer(pointer);
    _activePointer = null;
    _velocityTracker = null;
    _accepted = false;
  }

  @override
  void acceptGesture(int pointer) {
    if (pointer == _activePointer) {
      _accepted = true;
    }
  }

  @override
  void rejectGesture(int pointer) {
    if (pointer == _activePointer) {
      _finishTracking(pointer);
      if (!_dispatchedEnd) {
        _dispatchedEnd = true;
        onCancel?.call();
      }
    }
  }

  @override
  void didStopTrackingLastPointer(int pointer) {
    _activePointer = null;
    _velocityTracker = null;
    _accepted = false;
  }
}

/// Soft finger-tracking radial glow painted inside the glass pill capsule
/// (pure Canvas paint — zero extra `BackdropFilter` nodes).
class _TabBarInteractiveGlow extends StatelessWidget {
  const _TabBarInteractiveGlow({
    required this.centerX,
    required this.progress,
    required this.scale,
    required this.isLight,
    required this.accentColor,
  });

  final double centerX;
  final double progress;
  final double scale;
  final bool isLight;
  final Color accentColor;

  @override
  Widget build(BuildContext context) {
    return ClipRRect(
      borderRadius: BorderRadius.circular(999),
      child: CustomPaint(
        painter: _InteractiveGlowPainter(
          centerX: centerX,
          progress: progress,
          scale: scale,
          isLight: isLight,
          accentColor: accentColor,
        ),
      ),
    );
  }
}

class _InteractiveGlowPainter extends CustomPainter {
  const _InteractiveGlowPainter({
    required this.centerX,
    required this.progress,
    required this.scale,
    required this.isLight,
    required this.accentColor,
  });

  final double centerX;
  final double progress;
  final double scale;
  final bool isLight;
  final Color accentColor;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty || progress <= 0.005) return;
    final clampedX = centerX.clamp(0.0, size.width);
    final center = Offset(clampedX, size.height * 0.5);
    final radius = math.max(24.0, size.height * 0.92 * scale.clamp(0.8, 4.0));

    final coreAlpha = (isLight ? 0.24 : 0.18) * progress;
    final midAlpha = (isLight ? 0.08 : 0.09) * progress;
    final shader = RadialGradient(
      colors: <Color>[
        Colors.white.withValues(alpha: coreAlpha),
        accentColor.withValues(alpha: midAlpha),
        Colors.transparent,
      ],
      stops: const <double>[0.0, 0.45, 1.0],
    ).createShader(Rect.fromCircle(center: center, radius: radius));

    canvas.drawRect(
      Offset.zero & size,
      Paint()
        ..shader = shader
        ..blendMode = BlendMode.plus,
    );
  }

  @override
  bool shouldRepaint(_InteractiveGlowPainter oldDelegate) {
    return oldDelegate.centerX != centerX ||
        oldDelegate.progress != progress ||
        oldDelegate.scale != scale ||
        oldDelegate.isLight != isLight ||
        oldDelegate.accentColor != accentColor;
  }
}

class _RestingIndicatorPill extends StatelessWidget {
  const _RestingIndicatorPill({
    required this.fillColor,
    required this.borderColor,
    required this.isMochi,
  });

  final Color fillColor;
  final Color borderColor;
  final bool isMochi;

  @override
  Widget build(BuildContext context) {
    return DecoratedBox(
      decoration: ShapeDecoration(
        shape: StadiumBorder(
          side: BorderSide(
            color: borderColor,
            width: 0.75,
            strokeAlign: BorderSide.strokeAlignInside,
          ),
        ),
        color: fillColor,
      ),
    );
  }
}

/// Protruding optical liquid-glass magnifier capsule shown while pressing,
/// scrubbing, or gliding across tabs. Renders above the tab icons/labels so
/// Impeller refracts and disperses them live.
class _ProtrudingLiquidLens extends StatelessWidget {
  const _ProtrudingLiquidLens({
    super.key,
    required this.useRealLiquidGlass,
    required this.refraction,
    required this.visibility,
    required this.isLight,
    required this.accentColor,
    required this.shadowColor,
  });

  final bool useRealLiquidGlass;
  final double refraction;
  final double visibility;
  final bool isLight;
  final Color accentColor;
  final Color shadowColor;

  @override
  Widget build(BuildContext context) {
    final rimOverlay = DecoratedBox(
      decoration: ShapeDecoration(
        shape: StadiumBorder(
          side: BorderSide(
            color:
                isLight
                    ? Colors.white.withValues(alpha: 0.88 * visibility)
                    : Colors.white.withValues(alpha: 0.62 * visibility),
            width: 1.25,
            strokeAlign: BorderSide.strokeAlignInside,
          ),
        ),
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: <Color>[
            Colors.white.withValues(
              alpha: (isLight ? 0.36 : 0.24) * visibility,
            ),
            Colors.transparent,
            accentColor.withValues(alpha: (isLight ? 0.11 : 0.16) * visibility),
          ],
          stops: const <double>[0.0, 0.48, 1.0],
        ),
      ),
      child: const SizedBox.expand(),
    );

    if (useRealLiquidGlass) {
      // Let the analytical SDF shader render the smooth bevel rim without
      // stacking a separate hard-edged outer StadiumBorder stroke on top.
      final subtleInnerSheen = DecoratedBox(
        decoration: ShapeDecoration(
          shape: const StadiumBorder(),
          gradient: LinearGradient(
            begin: Alignment.topLeft,
            end: Alignment.bottomRight,
            colors: <Color>[
              Colors.white.withValues(
                alpha: (isLight ? 0.16 : 0.10) * visibility,
              ),
              Colors.transparent,
              accentColor.withValues(
                alpha: (isLight ? 0.08 : 0.11) * visibility,
              ),
            ],
            stops: const <double>[0.0, 0.50, 1.0],
          ),
        ),
        child: const SizedBox.expand(),
      );

      return DecoratedBox(
        decoration: ShapeDecoration(
          shape: const StadiumBorder(),
          shadows: <BoxShadow>[
            BoxShadow(
              color: shadowColor.withValues(alpha: 0.45 * visibility),
              blurRadius: 18,
              offset: const Offset(0, 6),
            ),
          ],
        ),
        child: RepaintBoundary(
          child: DuskLiquidGlassBox(
            isPill: true,
            settings: DuskGlassSurface.liquidLensSettingsFor(
              refraction: refraction,
              isLight: isLight,
              visibility: visibility,
            ),
            child: subtleInnerSheen,
          ),
        ),
      );
    }

    // Graceful fallback when running in frosted/balanced/low-overhead or test.
    return DecoratedBox(
      decoration: ShapeDecoration(
        shape: StadiumBorder(
          side: BorderSide(
            color:
                isLight
                    ? accentColor.withValues(alpha: 0.36 * visibility)
                    : Colors.white.withValues(alpha: 0.48 * visibility),
            width: 1.25,
            strokeAlign: BorderSide.strokeAlignInside,
          ),
        ),
        color:
            isLight
                ? Colors.white.withValues(alpha: 0.24 * visibility)
                : Colors.white.withValues(alpha: 0.12 * visibility),
        shadows: <BoxShadow>[
          BoxShadow(
            color: shadowColor.withValues(alpha: 0.38 * visibility),
            blurRadius: 14,
            offset: const Offset(0, 5),
          ),
        ],
      ),
      child: rimOverlay,
    );
  }
}

class _LiquidTabItem extends StatelessWidget {
  const _LiquidTabItem({
    required this.spec,
    required this.selected,
    required this.focus,
    required this.pressProgress,
    required this.activeForeground,
    required this.inactiveForeground,
    required this.onSemanticTap,
  });

  final DuskTabDestination spec;
  final bool selected;
  final double focus;
  final double pressProgress;
  final Color activeForeground;
  final Color inactiveForeground;
  final VoidCallback onSemanticTap;

  @override
  Widget build(BuildContext context) {
    final fg =
        Color.lerp(
          inactiveForeground,
          activeForeground,
          focus.clamp(0.0, 1.0),
        ) ??
        (selected ? activeForeground : inactiveForeground);
    final zoomScale =
        1.0 + kIconPressScale * pressProgress * focus.clamp(0.0, 1.0);

    return Semantics(
      button: true,
      selected: selected,
      onTap: onSemanticTap,
      child: KeyedSubtree(
        key: Key(spec.keyName),
        child: ConstrainedBox(
          constraints: const BoxConstraints(
            minHeight: DuskSpacing.minTouchTarget,
            minWidth: DuskSpacing.minTouchTarget,
          ),
          child: Padding(
            padding: const EdgeInsets.symmetric(
              horizontal: DuskSpacing.space1,
              vertical: DuskSpacing.space1,
            ),
            child: Transform.scale(
              scale: zoomScale,
              alignment: Alignment.center,
              child: Column(
                mainAxisSize: MainAxisSize.min,
                mainAxisAlignment: MainAxisAlignment.center,
                children: <Widget>[
                  _LiquidTabIconWithBadge(
                    icon: selected ? spec.selectedIcon : spec.icon,
                    size: 20,
                    color: fg,
                    showBadge: spec.showBadge,
                    badgeCount: spec.badgeCount,
                  ),
                  const SizedBox(height: 2),
                  Text(
                    spec.label,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: DuskTypography.caption(fg),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _LiquidTabIconWithBadge extends StatelessWidget {
  const _LiquidTabIconWithBadge({
    required this.icon,
    this.size,
    this.color,
    this.showBadge = false,
    this.badgeCount = 0,
  });

  final IconData icon;
  final double? size;
  final Color? color;
  final bool showBadge;
  final int badgeCount;

  @override
  Widget build(BuildContext context) {
    final iconWidget = Icon(icon, size: size, color: color);
    if (badgeCount <= 0 && !showBadge) return iconWidget;
    final colors = DuskThemeColors.of(context);
    // Pending conflicts and a new version can apply at the same time, so the
    // update dot moves to the left corner instead of being dropped.
    final dotOnLeft = badgeCount > 0;
    return Stack(
      clipBehavior: Clip.none,
      children: <Widget>[
        iconWidget,
        if (badgeCount > 0)
          Positioned(
            right: -8,
            top: -6,
            child: DuskCountBadge(
              key: const Key('nav_conflict_badge'),
              count: badgeCount,
            ),
          ),
        if (showBadge)
          Positioned(
            left: dotOnLeft ? -3 : null,
            right: dotOnLeft ? null : -3,
            top: -3,
            child: Container(
              key: const Key('nav_update_badge'),
              width: 8,
              height: 8,
              decoration: BoxDecoration(
                color: colors.semanticDanger,
                shape: BoxShape.circle,
              ),
            ),
          ),
      ],
    );
  }
}
