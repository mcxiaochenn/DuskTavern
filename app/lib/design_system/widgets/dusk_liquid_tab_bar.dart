import 'dart:math' as math;

import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/design_system/motion/mochi_motion.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_scope.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:flutter/material.dart';
import 'package:flutter/physics.dart';
import 'package:flutter/services.dart';
import 'package:liquid_glass_renderer/liquid_glass_renderer.dart';

/// Fixed pill height ensuring crisp 1:1 half-height capsule curvature and
/// generous clearance for the protruding interactive liquid-glass lens.
const double _kTabBarHeight = 60.0;
const double _kTrackInset = DuskSpacing.space1;

/// Descriptor for a single destination in [DuskLiquidTabBar].
@immutable
class DuskTabDestination {
  const DuskTabDestination({
    required this.label,
    required this.icon,
    required this.selectedIcon,
    required this.keyName,
    this.showBadge = false,
  });

  final String label;
  final IconData icon;
  final IconData selectedIcon;
  final String keyName;
  final bool showBadge;
}

/// Floating pill glass navigation bar aligned with iOS 26 / SukiSU Nova:
/// - Resting state: subtle translucent inset capsule under the active tab.
/// - Interactive state (long-press or horizontal drag): smoothly morphs into
///   an oversized protruding `LiquidGlass` optical magnifier lens rendered
///   *above* the tab icons and labels so they refract and disperse live
///   through the glass droplet, with velocity-coupled jelly squash-and-stretch
///   and haptic slot ticks.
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
    with TickerProviderStateMixin {
  late final AnimationController _posController;
  late final AnimationController _liftController;
  late final AnimationController _stretchController;

  bool _scrubbing = false;
  int _hoverIndex = 0;
  double? _lastLongPressX;

  @override
  void initState() {
    super.initState();
    _hoverIndex = widget.currentIndex;
    _posController = AnimationController.unbounded(
      vsync: this,
      value: widget.currentIndex.toDouble(),
    );
    _liftController = AnimationController.unbounded(vsync: this, value: 0.0);
    _stretchController = AnimationController.unbounded(vsync: this, value: 0.0);
  }

  @override
  void didUpdateWidget(covariant DuskLiquidTabBar oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!_scrubbing && oldWidget.currentIndex != widget.currentIndex) {
      _hoverIndex = widget.currentIndex;
      _animatePositionTo(widget.currentIndex.toDouble());
    }
  }

  @override
  void dispose() {
    _posController.dispose();
    _liftController.dispose();
    _stretchController.dispose();
    super.dispose();
  }

  bool get _reduceMotion =>
      MediaQuery.maybeOf(context)?.disableAnimations ?? false;

  void _animatePositionTo(double target, {double velocity = 0.0}) {
    if (_reduceMotion) {
      _posController.value = target;
      _stretchController.value = 0.0;
      return;
    }
    final distance = (target - _posController.value).abs();
    final simulation = SpringSimulation(
      MochiMotionTokens.liquidBounce,
      _posController.value,
      target,
      velocity,
    );
    _posController.animateWith(simulation);

    final impulse = (distance * 0.14).clamp(0.05, 0.24);
    _stretchController.animateWith(
      SpringSimulation(MochiMotionTokens.liquidBounce, impulse, 0.0, -1.8),
    );
  }

  void _animateLift(double target) {
    if (_reduceMotion) {
      _liftController.value = target;
      return;
    }
    final spring =
        target > 0.5
            ? MochiMotionTokens.liquidBounce
            : MochiMotionTokens.liquidBounce;
    _liftController.animateWith(
      SpringSimulation(spring, _liftController.value, target, 0.0),
    );
  }

  int _indexFromTrackX(double trackX, double trackWidth) {
    final count = widget.destinations.length;
    if (count <= 1 || trackWidth <= 0) return 0;
    final slotWidth = trackWidth / count;
    return (trackX / slotWidth).floor().clamp(0, count - 1);
  }

  double _rubberBandPos(double rawPos, int maxIndex) {
    if (rawPos < 0) {
      return rawPos * 0.22;
    }
    if (rawPos > maxIndex) {
      return maxIndex + (rawPos - maxIndex) * 0.22;
    }
    return rawPos;
  }

  void _beginScrub(double localX, double trackWidth) {
    final trackX = localX - _kTrackInset;
    final count = widget.destinations.length;
    final slotWidth = count > 0 ? trackWidth / count : 1.0;
    final idx = _indexFromTrackX(trackX, trackWidth);

    _scrubbing = true;
    _posController.stop();
    if (count > 1 && trackWidth > 0) {
      final rawPos = (trackX / slotWidth) - 0.5;
      _posController.value = _rubberBandPos(rawPos, count - 1);
    }
    _animateLift(1.0);
    if (idx != _hoverIndex) {
      _hoverIndex = idx;
      HapticFeedback.selectionClick();
    } else {
      HapticFeedback.lightImpact();
    }
    setState(() {});
  }

  void _updateScrub(double localX, double deltaX, double trackWidth) {
    if (!_scrubbing) return;
    final count = widget.destinations.length;
    if (count <= 1 || trackWidth <= 0) return;
    final trackX = localX - _kTrackInset;
    final slotWidth = trackWidth / count;
    final rawPos = (trackX / slotWidth) - 0.5;
    final dampedPos = _rubberBandPos(rawPos, count - 1);
    _posController.value = dampedPos;

    final targetStretch = (deltaX.abs() / 24.0).clamp(0.0, 0.28);
    _stretchController.value =
        _stretchController.value * 0.58 + targetStretch * 0.42;

    final nextHover = dampedPos.round().clamp(0, count - 1);
    if (nextHover != _hoverIndex) {
      _hoverIndex = nextHover;
      HapticFeedback.selectionClick();
      setState(() {});
    }
  }

  void _endScrub({double primaryVelocity = 0.0, required double trackWidth}) {
    if (!_scrubbing) return;
    _scrubbing = false;
    _lastLongPressX = null;
    final count = widget.destinations.length;
    final slotWidth = count > 0 ? trackWidth / count : 1.0;
    final velocityInSlots = slotWidth > 0 ? primaryVelocity / slotWidth : 0.0;

    final projected = _posController.value + velocityInSlots * 0.08;
    final targetIndex = projected.round().clamp(0, count - 1);
    _hoverIndex = targetIndex;

    _animateLift(0.0);
    _animatePositionTo(
      targetIndex.toDouble(),
      velocity: velocityInSlots.clamp(-14.0, 14.0),
    );
    setState(() {});
    widget.onSelect(targetIndex);
  }

  void _cancelScrub() {
    if (!_scrubbing) return;
    _scrubbing = false;
    _lastLongPressX = null;
    _hoverIndex = widget.currentIndex;
    _animateLift(0.0);
    _animatePositionTo(widget.currentIndex.toDouble());
    setState(() {});
  }

  void _handleTapItem(int index) {
    _hoverIndex = index;
    _animateLift(0.0);
    _animatePositionTo(index.toDouble());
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
          final trackWidth = math.max(0.0, totalWidth - _kTrackInset * 2);
          final slotWidth = count > 0 ? trackWidth / count : 0.0;

          return GestureDetector(
            behavior: HitTestBehavior.opaque,
            onHorizontalDragStart:
                (d) => _beginScrub(d.localPosition.dx, trackWidth),
            onHorizontalDragUpdate:
                (d) => _updateScrub(
                  d.localPosition.dx,
                  d.primaryDelta ?? 0.0,
                  trackWidth,
                ),
            onHorizontalDragEnd:
                (d) => _endScrub(
                  primaryVelocity: d.primaryVelocity ?? 0.0,
                  trackWidth: trackWidth,
                ),
            onHorizontalDragCancel: _cancelScrub,
            onLongPressStart: (d) {
              _lastLongPressX = d.localPosition.dx;
              _beginScrub(d.localPosition.dx, trackWidth);
            },
            onLongPressMoveUpdate: (d) {
              final prev = _lastLongPressX ?? d.localPosition.dx;
              final delta = d.localPosition.dx - prev;
              _lastLongPressX = d.localPosition.dx;
              _updateScrub(d.localPosition.dx, delta, trackWidth);
            },
            onLongPressEnd:
                (d) => _endScrub(
                  primaryVelocity: d.velocity.pixelsPerSecond.dx,
                  trackWidth: trackWidth,
                ),
            onLongPressCancel: _cancelScrub,
            child: Stack(
              clipBehavior: Clip.none,
              children: <Widget>[
                // 1. Base floating pill glass capsule (zero corner jaggies).
                Positioned.fill(
                  child: DuskGlassSurface(
                    tier: GlassTier.standard,
                    quality: widget.quality,
                    isPill: true,
                    padding: const EdgeInsets.all(_kTrackInset),
                    child: Stack(
                      clipBehavior: Clip.none,
                      children: <Widget>[
                        // 2. Resting inset capsule (fades out as lens lifts).
                        AnimatedBuilder(
                          animation: Listenable.merge(<Listenable>[
                            _posController,
                            _liftController,
                            _stretchController,
                          ]),
                          builder: (context, _) {
                            final maxIdx = math.max(0, count - 1).toDouble();
                            final clampedPos = _posController.value.clamp(
                              0.0,
                              maxIdx,
                            );
                            final lift = _liftController.value.clamp(0.0, 1.0);
                            final restOpacity = (1.0 - lift * 1.4).clamp(
                              0.0,
                              1.0,
                            );
                            if (restOpacity <= 0.01) {
                              return const SizedBox.shrink();
                            }
                            final stretch = _stretchController.value.clamp(
                              -0.16,
                              0.22,
                            );
                            final scaleX = (1.0 + stretch * 0.7).clamp(
                              0.88,
                              1.18,
                            );
                            final scaleY = (1.0 - stretch * 0.25).clamp(
                              0.90,
                              1.08,
                            );
                            return Positioned(
                              left: clampedPos * slotWidth,
                              top: 0,
                              bottom: 0,
                              width: slotWidth,
                              child: IgnorePointer(
                                child: Opacity(
                                  opacity: restOpacity,
                                  child: Transform.scale(
                                    scaleX: scaleX,
                                    scaleY: scaleY,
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
                            );
                          },
                        ),
                        // 3. Foreground tab items (refracted by the lens above).
                        Row(
                          children: <Widget>[
                            for (var i = 0; i < count; i++)
                              Expanded(
                                child: _LiquidTabItem(
                                  spec: widget.destinations[i],
                                  selected:
                                      _scrubbing
                                          ? i == _hoverIndex
                                          : i == widget.currentIndex,
                                  activeForeground: activeForeground,
                                  inactiveForeground: colors.textSecondary,
                                  onTap: () => _handleTapItem(i),
                                ),
                              ),
                          ],
                        ),
                      ],
                    ),
                  ),
                ),
                // 4. Protruding SukiSU Nova-style liquid glass magnifier lens.
                AnimatedBuilder(
                  animation: Listenable.merge(<Listenable>[
                    _posController,
                    _liftController,
                    _stretchController,
                  ]),
                  builder: (context, _) {
                    final lift = _liftController.value.clamp(0.0, 1.25);
                    if (lift <= 0.02 || slotWidth <= 0) {
                      return const SizedBox.shrink();
                    }
                    final rawPos = _posController.value;
                    final maxIdx = math.max(0, count - 1).toDouble();
                    final clampedPos = rawPos.clamp(0.0, maxIdx);
                    final overscroll = (rawPos - clampedPos).abs();
                    final stretch = _stretchController.value.clamp(-0.18, 0.28);

                    final lensWidth = slotWidth * (1.0 + 0.16 * lift);
                    final lensHeight =
                        (_kTabBarHeight - _kTrackInset * 2) + 14.0 * lift;
                    final slotCenterX =
                        _kTrackInset + (clampedPos + 0.5) * slotWidth;
                    final left = slotCenterX - lensWidth / 2;
                    final top = (_kTabBarHeight - lensHeight) / 2;

                    final edgeSquish = (overscroll * 0.24).clamp(0.0, 0.14);
                    final scaleX = (1.0 + stretch - edgeSquish).clamp(
                      0.86,
                      1.24,
                    );
                    final scaleY = (1.0 - stretch * 0.32 + edgeSquish * 0.30)
                        .clamp(0.86, 1.14);

                    return Positioned(
                      left: left,
                      top: top,
                      width: lensWidth,
                      height: lensHeight,
                      child: IgnorePointer(
                        child: Transform.scale(
                          scaleX: scaleX,
                          scaleY: scaleY,
                          alignment:
                              rawPos < 0
                                  ? Alignment.centerLeft
                                  : rawPos > maxIdx
                                  ? Alignment.centerRight
                                  : Alignment.center,
                          child: _ProtrudingLiquidLens(
                            key: const Key('tab_bar_liquid_lens'),
                            useRealLiquidGlass: useRealLiquidLens,
                            refraction: glassScope.refraction,
                            visibility: lift.clamp(0.0, 1.0),
                            isLight: widget.isLight,
                            accentColor: colors.brandPrimary,
                            shadowColor: colors.glassShadow,
                          ),
                        ),
                      ),
                    );
                  },
                ),
              ],
            ),
          );
        },
      ),
    );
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

/// Protruding optical liquid-glass magnifier capsule shown while pressing or
/// dragging across tabs. Renders above the tab icons/labels so Impeller
/// refracts and disperses them live like SukiSU Nova / Apple iOS 26.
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
                    ? Colors.white.withValues(alpha: 0.85 * visibility)
                    : Colors.white.withValues(alpha: 0.55 * visibility),
            width: 1.2,
            strokeAlign: BorderSide.strokeAlignInside,
          ),
        ),
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: <Color>[
            Colors.white.withValues(
              alpha: (isLight ? 0.34 : 0.22) * visibility,
            ),
            Colors.transparent,
            accentColor.withValues(alpha: (isLight ? 0.10 : 0.14) * visibility),
          ],
          stops: const <double>[0.0, 0.48, 1.0],
        ),
      ),
      child: const SizedBox.expand(),
    );

    if (useRealLiquidGlass) {
      return DecoratedBox(
        decoration: ShapeDecoration(
          shape: const LiquidRoundedRectangle(borderRadius: 999.0),
          shadows: <BoxShadow>[
            BoxShadow(
              color: shadowColor.withValues(alpha: 0.45 * visibility),
              blurRadius: 16,
              offset: const Offset(0, 6),
            ),
          ],
        ),
        child: LiquidGlass.withOwnLayer(
          shape: const LiquidRoundedRectangle(borderRadius: 999.0),
          settings: DuskGlassSurface.liquidLensSettingsFor(
            refraction: refraction,
            isLight: isLight,
            visibility: visibility,
          ),
          clipBehavior: Clip.antiAlias,
          child: rimOverlay,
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
    required this.activeForeground,
    required this.inactiveForeground,
    required this.onTap,
  });

  final DuskTabDestination spec;
  final bool selected;
  final Color activeForeground;
  final Color inactiveForeground;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final fg = selected ? activeForeground : inactiveForeground;

    return Semantics(
      button: true,
      selected: selected,
      child: GestureDetector(
        key: Key(spec.keyName),
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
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
            child: Column(
              mainAxisSize: MainAxisSize.min,
              mainAxisAlignment: MainAxisAlignment.center,
              children: <Widget>[
                _LiquidTabIconWithBadge(
                  icon: selected ? spec.selectedIcon : spec.icon,
                  size: 20,
                  color: fg,
                  showBadge: spec.showBadge,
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
    );
  }
}

class _LiquidTabIconWithBadge extends StatelessWidget {
  const _LiquidTabIconWithBadge({
    required this.icon,
    this.size,
    this.color,
    this.showBadge = false,
  });

  final IconData icon;
  final double? size;
  final Color? color;
  final bool showBadge;

  @override
  Widget build(BuildContext context) {
    final iconWidget = Icon(icon, size: size, color: color);
    if (!showBadge) return iconWidget;
    final colors = DuskThemeColors.of(context);
    return Stack(
      clipBehavior: Clip.none,
      children: <Widget>[
        iconWidget,
        Positioned(
          right: -3,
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
