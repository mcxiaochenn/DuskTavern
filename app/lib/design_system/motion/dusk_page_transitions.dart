import 'package:animations/animations.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_motion.dart';
import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';

/// Wallpaper-safe Mochi/MD3 page transitions builder with configurable
/// swipe-back gesture.
///
/// Crucially, `route.isFirst` still animates its outgoing `secondaryAnimation`
/// (fading out quickly before the incoming route fades in) so two translucent
/// dark-mode surfaces over a wallpaper never double-stack and darken the screen
/// during transitions.
class DuskSwipeBackPageTransitionsBuilder extends PageTransitionsBuilder {
  const DuskSwipeBackPageTransitionsBuilder({
    this.swipeZone = SwipeBackZone.edge,
    this.motionLevel = MotionLevel.full,
    this.uiStyle = UiStyleMode.mochi,
  });

  final SwipeBackZone swipeZone;
  final MotionLevel motionLevel;
  final UiStyleMode uiStyle;

  @override
  Widget buildTransitions<T>(
    PageRoute<T> route,
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
    Widget child,
  ) {
    if (motionLevel == MotionLevel.off) {
      return child;
    }

    final width = MediaQuery.sizeOf(context).width;
    final edgeWidth = swipeZone == SwipeBackZone.wide ? width * 0.40 : 28.0;

    final Widget transition;
    if (motionLevel == MotionLevel.reduced) {
      transition = _buildCrossFade(
        route: route,
        animation: animation,
        secondaryAnimation: secondaryAnimation,
        child: child,
      );
    } else if (uiStyle == UiStyleMode.material3) {
      transition = SharedAxisTransition(
        animation: route.isFirst ? kAlwaysCompleteAnimation : animation,
        secondaryAnimation: secondaryAnimation,
        transitionType: SharedAxisTransitionType.horizontal,
        fillColor: Colors.transparent,
        child: child,
      );
    } else {
      // Mochi style: staggered cross-fade + subtle parallax slide so wallpaper
      // underneath remains crystal clear with zero double-darkening overlap.
      transition = _buildMochiCrossSlide(
        route: route,
        animation: animation,
        secondaryAnimation: secondaryAnimation,
        child: child,
      );
    }

    if (route.isFirst) {
      return transition;
    }

    return _DuskSwipeBackDetector<T>(
      route: route,
      edgeWidth: edgeWidth,
      child: transition,
    );
  }

  Widget _buildCrossFade<T>({
    required PageRoute<T> route,
    required Animation<double> animation,
    required Animation<double> secondaryAnimation,
    required Widget child,
  }) {
    final fadeOut = Tween<double>(begin: 1.0, end: 0.0).animate(
      CurvedAnimation(
        parent: secondaryAnimation,
        curve: const Interval(0.0, 0.45, curve: Curves.easeOut),
      ),
    );
    final fadeIn =
        route.isFirst
            ? kAlwaysCompleteAnimation
            : Tween<double>(begin: 0.0, end: 1.0).animate(
              CurvedAnimation(
                parent: animation,
                curve: const Interval(0.20, 1.0, curve: Curves.easeOut),
              ),
            );
    return FadeTransition(
      opacity: fadeOut,
      child: FadeTransition(opacity: fadeIn, child: child),
    );
  }

  Widget _buildMochiCrossSlide<T>({
    required PageRoute<T> route,
    required Animation<double> animation,
    required Animation<double> secondaryAnimation,
    required Widget child,
  }) {
    final exitFade = Tween<double>(begin: 1.0, end: 0.0).animate(
      CurvedAnimation(
        parent: secondaryAnimation,
        curve: const Interval(0.0, 0.42, curve: Curves.easeOutCubic),
        reverseCurve: const Interval(0.55, 1.0, curve: Curves.easeInCubic),
      ),
    );
    final exitSlide = Tween<Offset>(
      begin: Offset.zero,
      end: const Offset(-0.05, 0.0),
    ).animate(
      CurvedAnimation(
        parent: secondaryAnimation,
        curve: Curves.easeOutCubic,
        reverseCurve: Curves.easeInCubic,
      ),
    );

    Widget result = SlideTransition(
      position: exitSlide,
      child: FadeTransition(opacity: exitFade, child: child),
    );

    if (!route.isFirst) {
      final enterFade = Tween<double>(begin: 0.0, end: 1.0).animate(
        CurvedAnimation(
          parent: animation,
          curve: const Interval(0.18, 1.0, curve: Curves.easeOutCubic),
          reverseCurve: const Interval(0.0, 0.45, curve: Curves.easeInCubic),
        ),
      );
      final enterSlide = Tween<Offset>(
        begin: const Offset(0.07, 0.0),
        end: Offset.zero,
      ).animate(
        CurvedAnimation(
          parent: animation,
          curve: Curves.easeOutCubic,
          reverseCurve: Curves.easeInCubic,
        ),
      );
      result = SlideTransition(
        position: enterSlide,
        child: FadeTransition(opacity: enterFade, child: result),
      );
    }

    return result;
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

/// Builds a [PageTransitionsTheme] matching the user's back-gesture settings
/// and active [UiStyleMode]. Predictive back is opt-in (off by default).
PageTransitionsTheme buildDuskPageTransitionsTheme(
  BackGestureMode mode,
  SwipeBackZone zone,
  MotionLevel level, {
  UiStyleMode uiStyle = UiStyleMode.mochi,
}) {
  final PageTransitionsBuilder builder = switch (mode) {
    BackGestureMode.predictive => const PredictiveBackPageTransitionsBuilder(
      fallbackColor: Colors.transparent,
    ),
    BackGestureMode.iosSwipe => DuskSwipeBackPageTransitionsBuilder(
      swipeZone: zone,
      motionLevel: level,
      uiStyle: uiStyle,
    ),
    BackGestureMode.system =>
      uiStyle == UiStyleMode.material3
          ? const SharedAxisPageTransitionsBuilder(
            transitionType: SharedAxisTransitionType.horizontal,
            fillColor: Colors.transparent,
          )
          : DuskSwipeBackPageTransitionsBuilder(
            swipeZone: zone,
            motionLevel: level,
            uiStyle: uiStyle,
          ),
  };

  return PageTransitionsTheme(
    builders: <TargetPlatform, PageTransitionsBuilder>{
      for (final platform in TargetPlatform.values) platform: builder,
    },
  );
}

/// Vertical spring/shared-axis modal transition page for editors & creation flows.
CustomTransitionPage<void> buildDuskModalPage({
  required LocalKey key,
  required Widget child,
}) {
  return CustomTransitionPage<void>(
    key: key,
    transitionDuration: DuskMotion.long,
    reverseTransitionDuration: DuskMotion.medium,
    child: child,
    transitionsBuilder: (context, animation, secondaryAnimation, pageChild) {
      final disable = MediaQuery.maybeOf(context)?.disableAnimations ?? false;
      if (disable) return pageChild;
      final uiStyle = DuskUiStyleTheme.of(context);
      if (uiStyle.isMaterial3) {
        return SharedAxisTransition(
          animation: animation,
          secondaryAnimation: secondaryAnimation,
          transitionType: SharedAxisTransitionType.vertical,
          fillColor: Colors.transparent,
          child: pageChild,
        );
      }
      final curved = CurvedAnimation(
        parent: animation,
        curve: Curves.easeOutCubic,
        reverseCurve: Curves.easeInCubic,
      );
      return FadeTransition(
        opacity: Tween<double>(begin: 0.0, end: 1.0).animate(curved),
        child: SlideTransition(
          position: Tween<Offset>(
            begin: const Offset(0, 0.08),
            end: Offset.zero,
          ).animate(curved),
          child: pageChild,
        ),
      );
    },
  );
}
