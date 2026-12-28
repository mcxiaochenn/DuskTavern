import 'dart:math' as math;

import 'package:dusk_tavern/design_system/motion/mochi_motion.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:flutter/material.dart';
import 'package:flutter/physics.dart';
import 'package:flutter/services.dart';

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

/// Floating pill glass navigation bar with:
/// - Single continuous spring-driven indicator (eliminates tap jitter/flicker).
/// - Press-and-drag horizontal scrubbing across tabs with rubber-band edge
///   resistance, velocity-coupled jelly squash-and-stretch ("duangduang"
///   liquid glass feel), and haptic ticks on slot crossings.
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

  bool _dragging = false;
  int _hoverIndex = 0;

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
    if (!_dragging && oldWidget.currentIndex != widget.currentIndex) {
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

    // Trigger a playful squash-and-stretch impulse proportional to travel.
    final impulse = (distance * 0.12).clamp(0.04, 0.22);
    _stretchController.animateWith(
      SpringSimulation(MochiMotionTokens.liquidBounce, impulse, 0.0, -1.6),
    );
  }

  void _animateLift(double target) {
    if (_reduceMotion) {
      _liftController.value = target;
      return;
    }
    final spring =
        target > 0.5
            ? MochiMotionTokens.pressDown
            : MochiMotionTokens.liquidBounce;
    _liftController.animateWith(
      SpringSimulation(spring, _liftController.value, target, 0.0),
    );
  }

  int _indexFromLocalX(double localX, double trackWidth) {
    final count = widget.destinations.length;
    if (count <= 1 || trackWidth <= 0) return 0;
    final slotWidth = trackWidth / count;
    return (localX / slotWidth).floor().clamp(0, count - 1);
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

  void _onDragStart(DragStartDetails details, double trackWidth) {
    _dragging = true;
    _posController.stop();
    _animateLift(1.0);
    final idx = _indexFromLocalX(details.localPosition.dx, trackWidth);
    if (idx != _hoverIndex) {
      _hoverIndex = idx;
      HapticFeedback.selectionClick();
    }
    setState(() {});
  }

  void _onDragUpdate(DragUpdateDetails details, double trackWidth) {
    if (!_dragging) return;
    final count = widget.destinations.length;
    if (count <= 1 || trackWidth <= 0) return;
    final slotWidth = trackWidth / count;
    final rawPos = (details.localPosition.dx / slotWidth) - 0.5;
    final dampedPos = _rubberBandPos(rawPos, count - 1);
    _posController.value = dampedPos;

    // Velocity-coupled jelly stretch while scrubbing.
    final delta = (details.primaryDelta ?? 0.0).abs();
    final targetStretch = (delta / 28.0).clamp(0.0, 0.26);
    _stretchController.value =
        _stretchController.value * 0.6 + targetStretch * 0.4;

    final nextHover = dampedPos.round().clamp(0, count - 1);
    if (nextHover != _hoverIndex) {
      _hoverIndex = nextHover;
      HapticFeedback.selectionClick();
      setState(() {});
    }
  }

  void _onDragEnd(DragEndDetails details, double trackWidth) {
    if (!_dragging) return;
    _dragging = false;
    final count = widget.destinations.length;
    final slotWidth = count > 0 ? trackWidth / count : 1.0;
    final velocityInSlots =
        slotWidth > 0 ? (details.primaryVelocity ?? 0.0) / slotWidth : 0.0;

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

  void _onDragCancel() {
    if (!_dragging) return;
    _dragging = false;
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
    final activeForeground =
        widget.isLight ? colors.brandPrimaryDeep : colors.brandPrimary;
    final activeFill = Color.alphaBlend(
      colors.brandTintSubtle,
      widget.isLight ? colors.surfaceBase : colors.surfaceElevated2,
    );
    final count = widget.destinations.length;

    return DuskGlassSurface(
      tier: GlassTier.standard,
      quality: widget.quality,
      isPill: true,
      // Equal 4dp inset on all 4 sides keeps the inner StadiumBorder pill
      // strictly concentric with the outer half-height liquid glass capsule.
      padding: const EdgeInsets.all(DuskSpacing.space1),
      child: LayoutBuilder(
        builder: (context, constraints) {
          final trackWidth = constraints.maxWidth;
          final slotWidth = count > 0 ? trackWidth / count : 0.0;

          return ClipRRect(
            borderRadius: BorderRadius.circular(999),
            clipBehavior: Clip.antiAlias,
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              onHorizontalDragStart: (d) => _onDragStart(d, trackWidth),
              onHorizontalDragUpdate: (d) => _onDragUpdate(d, trackWidth),
              onHorizontalDragEnd: (d) => _onDragEnd(d, trackWidth),
              onHorizontalDragCancel: _onDragCancel,
              child: Stack(
                clipBehavior: Clip.hardEdge,
                children: <Widget>[
                  // Continuous spring-driven liquid glass pill indicator
                  AnimatedBuilder(
                    animation: Listenable.merge(<Listenable>[
                      _posController,
                      _liftController,
                      _stretchController,
                    ]),
                    builder: (context, _) {
                      final rawPos = _posController.value;
                      final maxIdx = math.max(0, count - 1).toDouble();
                      final clampedPos = rawPos.clamp(0.0, maxIdx);
                      final overscroll = (rawPos - clampedPos).abs();
                      final lift = _liftController.value.clamp(0.0, 1.4);
                      final stretch = _stretchController.value.clamp(
                        -0.2,
                        0.26,
                      );
                      // Convert edge rubber-band into gentle horizontal squish
                      // instead of overflowing past the outer capsule border.
                      final edgeSquish = (overscroll * 0.25).clamp(0.0, 0.14);
                      final scaleX = (1.0 + lift * 0.06 + stretch - edgeSquish)
                          .clamp(0.86, 1.24);
                      final scaleY = (1.0 +
                              lift * 0.06 -
                              stretch * 0.35 +
                              edgeSquish * 0.35)
                          .clamp(0.86, 1.14);
                      final left = clampedPos * slotWidth;

                      return Positioned(
                        left: left,
                        top: 0,
                        bottom: 0,
                        width: slotWidth,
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
                            child: _LiquidIndicatorPill(
                              fillColor: activeFill,
                              highlightColor: colors.glassTopHighlight,
                              borderColor:
                                  lift > 0.15
                                      ? colors.brandPrimary.withValues(
                                        alpha: widget.isLight ? 0.32 : 0.45,
                                      )
                                      : colors.borderSubtle,
                              shadowColor: colors.glassShadow,
                              elevated: lift > 0.1,
                              isLight: widget.isLight,
                              isMochi: uiStyle.isMochi,
                            ),
                          ),
                        ),
                      );
                    },
                  ),
                  // Foreground tab items
                  Row(
                    children: <Widget>[
                      for (var i = 0; i < count; i++)
                        Expanded(
                          child: _LiquidTabItem(
                            spec: widget.destinations[i],
                            selected:
                                _dragging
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
          );
        },
      ),
    );
  }
}

class _LiquidIndicatorPill extends StatelessWidget {
  const _LiquidIndicatorPill({
    required this.fillColor,
    required this.highlightColor,
    required this.borderColor,
    required this.shadowColor,
    required this.elevated,
    required this.isLight,
    required this.isMochi,
  });

  final Color fillColor;
  final Color highlightColor;
  final Color borderColor;
  final Color shadowColor;
  final bool elevated;
  final bool isLight;
  final bool isMochi;

  @override
  Widget build(BuildContext context) {
    final pillAlpha =
        elevated ? (isLight ? 0.72 : 0.62) : (isLight ? 0.88 : 0.78);
    return DecoratedBox(
      decoration: ShapeDecoration(
        shape: StadiumBorder(
          side: BorderSide(
            color: borderColor,
            width: elevated ? 1.25 : 0.8,
            strokeAlign: BorderSide.strokeAlignInside,
          ),
        ),
        gradient:
            isMochi
                ? LinearGradient(
                  begin: Alignment.topCenter,
                  end: Alignment.bottomCenter,
                  colors: <Color>[
                    Color.alphaBlend(
                      highlightColor.withValues(alpha: elevated ? 0.42 : 0.24),
                      fillColor.withValues(alpha: pillAlpha),
                    ),
                    fillColor.withValues(
                      alpha: math.max(0.45, pillAlpha - 0.10),
                    ),
                  ],
                )
                : null,
        color: isMochi ? null : fillColor.withValues(alpha: pillAlpha),
        shadows:
            elevated
                ? <BoxShadow>[
                  BoxShadow(
                    color: shadowColor,
                    blurRadius: 12,
                    offset: const Offset(0, 4),
                  ),
                ]
                : const <BoxShadow>[],
      ),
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
