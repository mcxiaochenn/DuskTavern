import 'package:dusk_tavern/design_system/tokens/dusk_motion.dart';
import 'package:flutter/cupertino.dart';
import 'package:flutter/material.dart';

/// Configurable iOS-style horizontal swipe-back page transitions builder.
/// Respects `PopScope(canPop: false)` so dirty editors block accidental drags.
class DuskSwipeBackPageTransitionsBuilder extends PageTransitionsBuilder {
  const DuskSwipeBackPageTransitionsBuilder({
    this.swipeZone = SwipeBackZone.edge,
    this.motionLevel = MotionLevel.full,
  });

  final SwipeBackZone swipeZone;
  final MotionLevel motionLevel;

  @override
  Widget buildTransitions<T>(
    PageRoute<T> route,
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
    Widget child,
  ) {
    if (motionLevel == MotionLevel.off || route.isFirst) {
      return child;
    }

    final width = MediaQuery.sizeOf(context).width;
    final edgeWidth = swipeZone == SwipeBackZone.wide ? width * 0.40 : 24.0;

    return _DuskSwipeBackDetector<T>(
      route: route,
      edgeWidth: edgeWidth,
      child:
          motionLevel == MotionLevel.reduced
              ? FadeTransition(opacity: animation, child: child)
              : CupertinoPageTransition(
                primaryRouteAnimation: animation,
                secondaryRouteAnimation: secondaryAnimation,
                linearTransition: false,
                child: child,
              ),
    );
  }
}

class _DuskSwipeBackDetector<T> extends StatefulWidget {
  const _DuskSwipeBackDetector({
    required this.route,
    required this.edgeWidth,
    required this.child,
  });

  final PageRoute<T> route;
  final double edgeWidth;
  final Widget child;

  @override
  State<_DuskSwipeBackDetector<T>> createState() =>
      _DuskSwipeBackDetectorState<T>();
}

class _DuskSwipeBackDetectorState<T> extends State<_DuskSwipeBackDetector<T>> {
  double _dragDistance = 0;
  bool _tracking = false;

  void _onDragStart(DragStartDetails details) {
    if (!widget.route.isCurrent ||
        widget.route.isFirst ||
        widget.route.popDisposition == RoutePopDisposition.doNotPop ||
        details.localPosition.dx > widget.edgeWidth) {
      _tracking = false;
      return;
    }
    _tracking = true;
    _dragDistance = 0;
  }

  void _onDragUpdate(DragUpdateDetails details) {
    if (!_tracking) return;
    _dragDistance += details.primaryDelta ?? 0;
  }

  void _onDragEnd(DragEndDetails details) {
    if (!_tracking) return;
    _tracking = false;
    final velocity = details.primaryVelocity ?? 0;
    final width = MediaQuery.sizeOf(context).width;
    if ((_dragDistance > width * 0.25 || velocity > 450) &&
        widget.route.popDisposition != RoutePopDisposition.doNotPop) {
      widget.route.navigator?.maybePop();
    }
    _dragDistance = 0;
  }

  @override
  Widget build(BuildContext context) {
    return GestureDetector(
      behavior: HitTestBehavior.translucent,
      onHorizontalDragStart: _onDragStart,
      onHorizontalDragUpdate: _onDragUpdate,
      onHorizontalDragEnd: _onDragEnd,
      child: widget.child,
    );
  }
}

/// Builds a [PageTransitionsTheme] matching the user's back-gesture settings.
PageTransitionsTheme buildDuskPageTransitionsTheme(
  BackGestureMode mode,
  SwipeBackZone zone,
  MotionLevel level,
) {
  final PageTransitionsBuilder builder = switch (mode) {
    BackGestureMode.iosSwipe => DuskSwipeBackPageTransitionsBuilder(
      swipeZone: zone,
      motionLevel: level,
    ),
    BackGestureMode.predictive => const PredictiveBackPageTransitionsBuilder(),
    BackGestureMode.system => const ZoomPageTransitionsBuilder(),
  };

  return PageTransitionsTheme(
    builders: <TargetPlatform, PageTransitionsBuilder>{
      for (final platform in TargetPlatform.values) platform: builder,
    },
  );
}
