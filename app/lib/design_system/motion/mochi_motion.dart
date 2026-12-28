import 'package:dusk_tavern/design_system/tokens/dusk_motion.dart';
import 'package:flutter/material.dart';
import 'package:flutter/physics.dart';
import 'package:flutter/services.dart';

/// Physics-based spring tokens adapted from the Mochi design philosophy
/// (inspired by `feice11/mochi-compose`, Apache-2.0 — soft, bouncy, and
/// finger-tracking spring motion).
abstract final class MochiMotionTokens {
  static const SpringDescription page = SpringDescription(
    mass: 1.0,
    stiffness: 290.0,
    damping: 29.0,
  );

  static const SpringDescription present = SpringDescription(
    mass: 1.0,
    stiffness: 320.0,
    damping: 27.0,
  );

  static const SpringDescription pop = SpringDescription(
    mass: 1.0,
    stiffness: 360.0,
    damping: 28.0,
  );

  static const SpringDescription control = SpringDescription(
    mass: 1.0,
    stiffness: 420.0,
    damping: 26.0,
  );

  static const SpringDescription settle = SpringDescription(
    mass: 1.0,
    stiffness: 300.0,
    damping: 24.0,
  );

  /// Playful low-damping spring for iOS-style liquid glass pill rebound.
  static const SpringDescription liquidBounce = SpringDescription(
    mass: 1.0,
    stiffness: 310.0,
    damping: 18.5,
  );

  static const SpringDescription pressDown = SpringDescription(
    mass: 1.0,
    stiffness: 520.0,
    damping: 32.0,
  );

  static const SpringDescription pressRelease = SpringDescription(
    mass: 1.0,
    stiffness: 380.0,
    damping: 21.0,
  );
}

/// Elastic spring press wrapper used by Mochi-mode interactive controls.
///
/// Uses a non-competing [Listener] so it never interferes with child
/// `InkWell` / `GestureDetector` gesture arenas or `Semantics` boundaries.
class MochiElasticTap extends StatefulWidget {
  const MochiElasticTap({
    super.key,
    required this.child,
    this.onTap,
    this.onLongPress,
    this.enabled = true,
    this.pressedScale = 0.965,
    this.enableHaptics = false,
  });

  final Widget child;
  final VoidCallback? onTap;
  final VoidCallback? onLongPress;
  final bool enabled;
  final double pressedScale;
  final bool enableHaptics;

  @override
  State<MochiElasticTap> createState() => _MochiElasticTapState();
}

class _MochiElasticTapState extends State<MochiElasticTap>
    with SingleTickerProviderStateMixin {
  late final AnimationController _controller;

  @override
  void initState() {
    super.initState();
    _controller = AnimationController.unbounded(vsync: this, value: 1.0);
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  bool get _active {
    if (!widget.enabled ||
        (widget.onTap == null && widget.onLongPress == null)) {
      return false;
    }
    final disable = MediaQuery.maybeOf(context)?.disableAnimations ?? false;
    return !disable;
  }

  void _animateTo(double target, SpringDescription spring) {
    final simulation = SpringSimulation(
      spring,
      _controller.value,
      target,
      _controller.velocity,
    );
    _controller.animateWith(simulation);
  }

  @override
  Widget build(BuildContext context) {
    if (!widget.enabled) {
      return widget.child;
    }
    return Listener(
      behavior: HitTestBehavior.translucent,
      onPointerDown: (_) {
        if (_active) {
          _animateTo(widget.pressedScale, MochiMotionTokens.pressDown);
        }
      },
      onPointerUp: (_) {
        if (_active) {
          _animateTo(1.0, MochiMotionTokens.pressRelease);
          if (widget.enableHaptics) {
            HapticFeedback.selectionClick();
          }
        }
      },
      onPointerCancel: (_) {
        if (_active) {
          _animateTo(1.0, MochiMotionTokens.pressRelease);
        }
      },
      child: AnimatedBuilder(
        animation: _controller,
        builder: (context, child) {
          final scale = _controller.value.clamp(0.88, 1.08);
          // Always keep Transform.scale in the tree so Element identity of
          // `child` (and its InkWell / GestureDetector) never unmounts between
          // pointerDown and pointerUp.
          return Transform.scale(
            scale: scale,
            alignment: Alignment.center,
            child: child,
          );
        },
        child: widget.child,
      ),
    );
  }
}

/// Resolves an elastic scale transition duration honoring [MotionLevel].
Duration mochiDurationFor(Duration base, MotionLevel level) =>
    DuskMotion.durationFor(base, level);
