import 'dart:math' as math;

import 'package:flutter/foundation.dart';

/// Inner inset between the outer floating tab bar pill and its inner tab track.
const double kTabBarTrackInset = 4.0;

/// Drag distance threshold (logical px) before continuous finger scrubbing
/// engages, filtering micro-jitter on stationary presses.
const double kTabDragSlop = 4.0;

/// Distance span (logical px) over which initial off-center touch bias inside
/// a tab cell is smoothly absorbed into direct finger tracking.
const double kTabDragHandoffSpan = 16.0;

/// Symmetric outward expansion (logical px) of the liquid-glass magnifier lens
/// on each side when fully pressed (`13.0 - 4.0 = 9.0dp` uniform concentric
/// protrusion beyond the bar capsule).
const double kLensGrowX = 13.0;
const double kLensGrowY = 13.0;

/// Maximum rubber-band overdrag past the first or last tab (in tab-width units).
const double kMaxEdgeOverdrag = 0.24;
const double _kEdgeOverdragSlope = 1.8;

/// Whole-bar elastic scaling and damped drag traction parameters.
const double kBarPressScale = 0.036;
const double kBarMaxDragShift = 5.5;
const double kBarDragSpan = 140.0;
const double kBarDragStretchX = 0.000022;
const double kBarDragStretchY = 0.000042;

/// Velocity-coupled jelly squash-and-stretch factors (per 1000 dp/s) and clamp.
const double kLensStretchXFactor = 0.135;
const double kLensStretchYFactor = 0.20;
const double kMaxLensStretchDeform = 0.22;

/// Focused icon magnification under the active liquid lens.
const double kIconPressScale = 0.18;

const double _kUnitThreshold = 0.0006;
const double _kPixelThreshold = 0.06;
const double _kStretchThreshold = 0.0005;

// Spring response (seconds) & damping ratios tuned for crisp, jelly-like
// liquid glass rebound (independently implemented in Dart, inspired by the
// Apache-2.0 physics models of Kyant0/AndroidLiquidGlass and feice11/mochi-compose).
const double _kPosSettleResponse = 0.36;
const double _kPosSettleDamping = 0.74;
const double _kPosFollowResponse = 0.11;
const double _kPosFollowDamping = 0.84;

const double _kPressInResponse = 0.18;
const double _kPressInDamping = 0.86;
const double _kPressOutResponse = 0.24;
const double _kPressOutDamping = 0.90;

// Slightly decoupled X / Y growth springs create an organic jelly phase offset.
const double _kGrowXInResponse = 0.25;
const double _kGrowXInDamping = 0.64;
const double _kGrowYInResponse = 0.27;
const double _kGrowYInDamping = 0.72;
const double _kGrowXOutResponse = 0.26;
const double _kGrowXOutDamping = 0.72;
const double _kGrowYOutResponse = 0.28;
const double _kGrowYOutDamping = 0.80;

const double _kBarInResponse = 0.30;
const double _kBarInDamping = 0.62;
const double _kBarOutResponse = 0.42;
const double _kBarOutDamping = 0.58;

const double _kPanInResponse = 0.18;
const double _kPanInDamping = 0.85;

const double _kGlowInResponse = 0.20;
const double _kGlowInDamping = 0.82;
const double _kGlowDragResponse = 0.48;
const double _kGlowDragDamping = 1.0;
const double _kGlowOutResponse = 0.58;
const double _kGlowOutDamping = 0.87;
const double _kGlowScaleOutResponse = 0.56;
const double _kGlowScaleOutDamping = 0.90;

// Low-damping jelly stretch spring driven by instantaneous lens speed.
const double _kStretchActiveResponse = 0.52;
const double _kStretchActiveDamping = 0.24;
const double _kStretchSettleResponse = 0.32;
const double _kStretchSettleDamping = 0.42;

const double _kReleaseHandoffDistance = 0.35;
const double _kReleaseHandoffMaxSeconds = 0.18;

const double _kTowardCenterLeadFactor = 0.25;
const double _kMaxInitialCellOffset = 0.6;

double _tanh(double x) {
  if (x > 10.0) return 1.0;
  if (x < -10.0) return -1.0;
  final e2x = math.exp(2.0 * x);
  return (e2x - 1.0) / (e2x + 1.0);
}

/// Closed-form analytical step for a unit-mass damped harmonic oscillator.
///
/// Numerically stable for arbitrary frame deltas [dt]. Writes `[nextValue,
/// nextVelocity]` into [out] and returns `true` if still in motion.
bool stepHarmonicSpring({
  required double current,
  required double velocity,
  required double target,
  required double response,
  required double dampingRatio,
  required double dt,
  required double threshold,
  required List<double> out,
}) {
  final x0 = current - target;
  if (x0 == 0.0 && velocity == 0.0) {
    out[0] = target;
    out[1] = 0.0;
    return false;
  }

  final omega = (2.0 * math.pi) / response;
  final double nextX;
  final double nextV;

  if (dampingRatio < 0.9999) {
    final zeta = dampingRatio.clamp(0.0, 0.9999);
    final omegaD = omega * math.sqrt(1.0 - zeta * zeta);
    final b = (velocity + zeta * omega * x0) / omegaD;
    final env = math.exp(-zeta * omega * dt);
    final angle = omegaD * dt;
    final c = math.cos(angle);
    final s = math.sin(angle);
    nextX = target + env * (x0 * c + b * s);
    nextV =
        env *
        ((b * omegaD - zeta * omega * x0) * c -
            (x0 * omegaD + zeta * omega * b) * s);
  } else {
    final b = velocity + omega * x0;
    final env = math.exp(-omega * dt);
    final term = x0 + b * dt;
    nextX = target + env * term;
    nextV = env * (b - omega * term);
  }

  if ((nextX - target).abs() <= threshold && nextV.abs() <= threshold * omega) {
    out[0] = target;
    out[1] = 0.0;
    return false;
  }

  out[0] = nextX;
  out[1] = nextV;
  return true;
}

/// Applies smooth hyperbolic-tangent rubber-banding past `[0, lastIndex]`.
double dampEdgeIndex(double index, double lastIndex) {
  final upper = math.max(0.0, lastIndex);
  if (index < 0.0) {
    return _tanh(index * _kEdgeOverdragSlope) * kMaxEdgeOverdrag;
  }
  if (index > upper) {
    return upper +
        _tanh((index - upper) * _kEdgeOverdragSlope) * kMaxEdgeOverdrag;
  }
  return index;
}

/// Maps cumulative horizontal drag distance [panPx] to a softly saturated bar
/// traction shift.
double barDragShiftPx(
  double panPx, {
  double spanPx = kBarDragSpan,
  double maxShiftPx = kBarMaxDragShift,
}) {
  if (spanPx <= 0.0 || maxShiftPx <= 0.0 || panPx == 0.0) {
    return 0.0;
  }
  return _tanh(panPx / spanPx) * maxShiftPx;
}

/// Horizontal lens stretch multiplier for signed jelly excitation [u].
double lensStretchScaleX(double u) {
  return 1.0 +
      (kLensStretchXFactor * u).clamp(
        -kMaxLensStretchDeform,
        kMaxLensStretchDeform,
      );
}

/// Vertical lens squash multiplier (volume-conserving complement of X stretch).
double lensStretchScaleY(double u) {
  return 1.0 -
      (kLensStretchYFactor * u).clamp(
        -kMaxLensStretchDeform,
        kMaxLensStretchDeform,
      );
}

/// Snaps an initial touch coordinate to its discrete tab cell `0..count-1`.
int snapPressTabIndex(double rawIndex, int count) {
  if (count <= 0) return 0;
  return rawIndex.round().clamp(0, count - 1);
}

/// Tracks press-and-scrub coordinates with a small drag slop and zero-jump
/// absorption of initial off-center touch bias inside a tab slot.
class DuskTabDragTracker {
  DuskTabDragTracker({
    this.dragSlopPx = kTabDragSlop,
    this.handoffSpanPx = kTabDragHandoffSpan,
  });

  final double dragSlopPx;
  final double handoffSpanPx;

  bool _dragging = false;
  bool get dragging => _dragging;

  double _currentIndex = 0.0;
  double get currentIndex => _currentIndex;

  double _downX = 0.0;
  double _lastX = 0.0;

  int onDown(double x, int count, double Function(double x) indexAt) {
    final initialTab = snapPressTabIndex(indexAt(x), count);
    _downX = x;
    _lastX = x;
    _dragging = false;
    _currentIndex = initialTab.toDouble();
    return initialTab;
  }

  bool onMove(double x, double Function(double x) indexAt) {
    if (!_dragging) {
      final dx = x - _downX;
      if (dx.abs() <= dragSlopPx) {
        return false;
      }
      _dragging = true;
      _lastX = _downX + (dx >= 0.0 ? dragSlopPx : -dragSlopPx);
    }
    final stepPx = (x - _lastX).abs();
    if (stepPx <= 0.0) {
      return false;
    }
    final rawPrev = indexAt(_lastX);
    final rawCur = indexAt(x);
    _lastX = x;

    final oldGap = _currentIndex - rawPrev;
    if (oldGap.abs() <= 1e-4) {
      _currentIndex = rawCur;
      return true;
    }

    final deltaRaw = rawCur - rawPrev;
    if (oldGap * deltaRaw > 0.0) {
      final candidate = _currentIndex + deltaRaw * _kTowardCenterLeadFactor;
      _currentIndex = (candidate - rawCur) * oldGap <= 0.0 ? rawCur : candidate;
    } else {
      final span = math.max(1.0, handoffSpanPx);
      final catchup = (stepPx / span) * _kMaxInitialCellOffset;
      final newGap =
          oldGap > 0.0
              ? math.max(0.0, oldGap - catchup)
              : math.min(0.0, oldGap + catchup);
      _currentIndex = rawCur + newGap;
    }
    return true;
  }

  double effectiveDragDx(double x) {
    if (!_dragging) return 0.0;
    final dx = x - _downX;
    if (dx > dragSlopPx) return dx - dragSlopPx;
    if (dx < -dragSlopPx) return dx + dragSlopPx;
    return 0.0;
  }

  void reset() {
    _dragging = false;
  }
}

/// Single-ticker multi-channel spring physics engine driving [DuskLiquidTabBar].
///
/// Independently implemented in Dart, combining the closed-form single-loop
/// harmonic spring architecture (`feice11/mochi-compose`, Apache-2.0) with
/// decoupled X/Y bounce, velocity-driven deformation, and release-handoff
/// shrink (`Kyant0/AndroidLiquidGlass`, Apache-2.0).
class DuskTabPhysicsEngine extends ChangeNotifier {
  DuskTabPhysicsEngine({
    double initialIndex = 0.0,
    double lastIndex = 0.0,
    double unitDp = 88.0,
    this.reduceMotion = false,
  }) : _value = initialIndex,
       _target = initialIndex,
       _posTarget = initialIndex,
       lastIndex = math.max(0.0, lastIndex),
       unitDp = math.max(1.0, unitDp);

  double lastIndex;
  double unitDp;
  bool reduceMotion;

  final List<double> _stepOut = <double>[0.0, 0.0];

  bool _held = false;
  bool get held => _held;

  bool _pendingShrink = false;
  double _handoffElapsed = 0.0;
  bool _dragGlowStarted = false;

  // 1. Tab position (in tab-index units).
  double _value;
  double _target;
  double _posTarget;
  double _posVel = 0.0;
  double _posResp = _kPosSettleResponse;
  double _posDamp = _kPosSettleDamping;

  // 2. Optical press intensity (0..1, drives refraction & rim visibility).
  double _pressProgress = 0.0;
  double _pressTarget = 0.0;
  double _pressVel = 0.0;
  double _pressResp = _kPressInResponse;
  double _pressDamp = _kPressInDamping;

  // 3. Decoupled X / Y lens growth progress (0..1 with slight jelly overshoot).
  double _growX = 0.0;
  double _growXTarget = 0.0;
  double _growXVel = 0.0;
  double _growXResp = _kGrowXInResponse;
  double _growXDamp = _kGrowXInDamping;

  double _growY = 0.0;
  double _growYTarget = 0.0;
  double _growYVel = 0.0;
  double _growYResp = _kGrowYInResponse;
  double _growYDamp = _kGrowYInDamping;

  // 4. Whole-bar elastic scale & damped horizontal traction.
  double _barProgress = 0.0;
  double _barTarget = 0.0;
  double _barVel = 0.0;
  double _barResp = _kBarInResponse;
  double _barDamp = _kBarInDamping;

  double _panValue = 0.0;
  double _panTarget = 0.0;
  double _panVel = 0.0;
  double _panResp = _kPanInResponse;
  double _panDamp = _kPanInDamping;

  // 5. Velocity-driven low-damping jelly stretch.
  double _stretch = 0.0;
  double _stretchVel = 0.0;

  // 6. Interactive finger-tracking glow inside the glass bar.
  double _glowProgress = 0.0;
  double _glowTarget = 0.0;
  double _glowVel = 0.0;
  double _glowResp = _kGlowInResponse;
  double _glowDamp = _kGlowInDamping;

  double _glowScale = 1.0;
  double _glowScaleTarget = 1.0;
  double _glowScaleVel = 0.0;
  double _glowScaleResp = _kGlowDragResponse;
  double _glowScaleDamp = _kGlowDragDamping;

  double _glowX = 0.0;
  double _glowXTarget = 0.0;
  double _glowXVel = 0.0;

  double get value => _value;
  double get target => _target;
  double get velocity => _posVel;
  double get pressProgress => _pressProgress;
  double get growX => _growX;
  double get growY => _growY;
  double get barProgress => _barProgress;
  double get panValue => _panValue;
  double get stretch => _stretch;
  double get glowProgress => _glowProgress;
  double get glowScale => _glowScale;
  double get glowX => _glowX;

  /// Whether the protruding liquid-glass lens should be mounted.
  bool get isLensActive =>
      _held ||
      _pendingShrink ||
      _pressProgress > 0.008 ||
      _growX > 0.008 ||
      _growY > 0.008;

  /// Whole-bar horizontal scale combining elastic press pop & drag stretch.
  double get barScaleX =>
      1.0 + kBarPressScale * _barProgress + kBarDragStretchX * _panValue.abs();

  /// Whole-bar vertical scale combining elastic press pop & drag compression.
  double get barScaleY =>
      1.0 + kBarPressScale * _barProgress - kBarDragStretchY * _panValue.abs();

  /// Whole-bar damped horizontal shift (logical px).
  double get barShift => barDragShiftPx(_panValue);

  /// Continuous focus weight (`0..1`) of tab [index] relative to current lens.
  double selectedness(int index) {
    final clampedPos = _value.clamp(0.0, math.max(0.0, lastIndex));
    return (1.0 - (clampedPos - index).abs()).clamp(0.0, 1.0);
  }

  /// Whether all spring channels have converged and the frame ticker can stop.
  bool get isSettled =>
      !_held &&
      !_pendingShrink &&
      (_value - _posTarget).abs() <= _kUnitThreshold &&
      _posVel.abs() <= 0.01 &&
      _pressProgress <= _kUnitThreshold &&
      _pressVel.abs() <= 0.01 &&
      _growX.abs() <= _kUnitThreshold &&
      _growXVel.abs() <= 0.01 &&
      _growY.abs() <= _kUnitThreshold &&
      _growYVel.abs() <= 0.01 &&
      _barProgress.abs() <= _kUnitThreshold &&
      _barVel.abs() <= 0.01 &&
      _panValue.abs() <= _kPixelThreshold &&
      _panVel.abs() <= 0.05 &&
      _stretch.abs() <= _kStretchThreshold &&
      _stretchVel.abs() <= 0.01 &&
      _glowProgress <= _kUnitThreshold &&
      _glowVel.abs() <= 0.01;

  /// Begins an immediate 0ms press on [index] at bar-local coordinate [localX].
  void press(double index, double localX) {
    _held = true;
    _pendingShrink = false;
    _handoffElapsed = 0.0;
    _dragGlowStarted = false;

    final damped = dampEdgeIndex(index, lastIndex);
    _target = damped;
    _posTarget = damped;
    _glowX = localX;
    _glowXTarget = localX;
    _glowXVel = 0.0;
    _glowScale = 1.0;
    _glowScaleTarget = 1.0;
    _glowScaleVel = 0.0;

    if (reduceMotion) {
      _value = damped;
      _posVel = 0.0;
      _pressProgress = 1.0;
      _pressTarget = 1.0;
      _pressVel = 0.0;
      _growX = 1.0;
      _growXTarget = 1.0;
      _growXVel = 0.0;
      _growY = 1.0;
      _growYTarget = 1.0;
      _growYVel = 0.0;
      _barProgress = 1.0;
      _barTarget = 1.0;
      _barVel = 0.0;
      _panValue = 0.0;
      _panTarget = 0.0;
      _panVel = 0.0;
      _stretch = 0.0;
      _stretchVel = 0.0;
      _glowProgress = 1.0;
      _glowTarget = 1.0;
      _glowVel = 0.0;
      notifyListeners();
      return;
    }

    _pressTarget = 1.0;
    _pressResp = _kPressInResponse;
    _pressDamp = _kPressInDamping;

    _growXTarget = 1.0;
    _growXResp = _kGrowXInResponse;
    _growXDamp = _kGrowXInDamping;

    _growYTarget = 1.0;
    _growYResp = _kGrowYInResponse;
    _growYDamp = _kGrowYInDamping;

    _barTarget = 1.0;
    _barResp = _kBarInResponse;
    _barDamp = _kBarInDamping;

    _panTarget = 0.0;
    _panResp = _kPanInResponse;
    _panDamp = _kPanInDamping;

    _glowTarget = 1.0;
    _glowResp = _kGlowInResponse;
    _glowDamp = _kGlowInDamping;

    _posResp = _kPosSettleResponse;
    _posDamp = _kPosSettleDamping;

    notifyListeners();
  }

  /// Updates continuous finger scrubbing target with rubber-band edge damping.
  void drag(double index, double effectiveDx, double localX) {
    final damped = dampEdgeIndex(index, lastIndex);
    _target = damped;
    _posTarget = damped;
    _glowXTarget = localX;

    if (reduceMotion) {
      _value = damped;
      _posVel = 0.0;
      _glowX = localX;
      _glowXVel = 0.0;
      _panValue = 0.0;
      _panTarget = 0.0;
      _panVel = 0.0;
      _stretch = 0.0;
      _stretchVel = 0.0;
      notifyListeners();
      return;
    }

    _posResp = _kPosFollowResponse;
    _posDamp = _kPosFollowDamping;

    if (!_dragGlowStarted) {
      _dragGlowStarted = true;
      _glowScaleTarget = 2.0;
      _glowScaleResp = _kGlowDragResponse;
      _glowScaleDamp = _kGlowDragDamping;
    }

    _panTarget = effectiveDx;
    _panResp = _kPanInResponse;
    _panDamp = _kPanInDamping;

    notifyListeners();
  }

  /// Releases the finger toward discrete tab [index].
  ///
  /// When the lens still has substantial distance to travel (e.g., tapping a
  /// distant tab or flinging across slots), enters Release Handoff so the
  /// inflated liquid droplet glides across and shrinks cleanly upon arrival.
  void release(double index, {double? velocityInSlots}) {
    _held = false;
    _dragGlowStarted = false;

    final maxIdx = lastIndex.round().clamp(0, 100);
    final settled = index.round().clamp(0, maxIdx).toDouble();
    _target = settled;
    _posTarget = settled;

    if (reduceMotion) {
      _pendingShrink = false;
      _handoffElapsed = 0.0;
      _value = settled;
      _posVel = 0.0;
      _pressProgress = 0.0;
      _pressTarget = 0.0;
      _pressVel = 0.0;
      _growX = 0.0;
      _growXTarget = 0.0;
      _growXVel = 0.0;
      _growY = 0.0;
      _growYTarget = 0.0;
      _growYVel = 0.0;
      _barProgress = 0.0;
      _barTarget = 0.0;
      _barVel = 0.0;
      _panValue = 0.0;
      _panTarget = 0.0;
      _panVel = 0.0;
      _stretch = 0.0;
      _stretchVel = 0.0;
      _glowProgress = 0.0;
      _glowTarget = 0.0;
      _glowVel = 0.0;
      _glowScale = 1.0;
      _glowScaleTarget = 1.0;
      _glowScaleVel = 0.0;
      notifyListeners();
      return;
    }

    if (velocityInSlots != null && velocityInSlots.isFinite) {
      _posVel = velocityInSlots.clamp(-14.0, 14.0);
    }
    _posResp = _kPosSettleResponse;
    _posDamp = _kPosSettleDamping;

    // Always let the whole bar begin rebounding immediately on finger lift.
    _panTarget = 0.0;
    _panResp = _kBarOutResponse;
    _panDamp = _kBarOutDamping;

    _glowTarget = 0.0;
    _glowResp = _kGlowOutResponse;
    _glowDamp = _kGlowOutDamping;
    _glowScaleTarget = 3.6;
    _glowScaleResp = _kGlowScaleOutResponse;
    _glowScaleDamp = _kGlowScaleOutDamping;

    if ((_value - settled).abs() > _kReleaseHandoffDistance) {
      _pendingShrink = true;
      _handoffElapsed = 0.0;
    } else {
      _triggerShrink();
    }

    notifyListeners();
  }

  /// Programmatic tab change (e.g., back navigation) without inflating the
  /// protruding press lens — glides the resting pill with jelly elasticity.
  void slideTo(double index, {double? velocityInSlots}) {
    final clamped = index.clamp(0.0, math.max(0.0, lastIndex)).toDouble();
    _target = clamped;
    _posTarget = clamped;

    if (reduceMotion) {
      _value = clamped;
      _posVel = 0.0;
      _stretch = 0.0;
      _stretchVel = 0.0;
      notifyListeners();
      return;
    }

    if (velocityInSlots != null && velocityInSlots.isFinite) {
      _posVel = velocityInSlots.clamp(-14.0, 14.0).toDouble();
    }
    _posResp = _kPosSettleResponse;
    _posDamp = _kPosSettleDamping;
    notifyListeners();
  }

  /// Immediately snaps position without animation (used when tab count changes).
  void snapTo(double index) {
    final clamped = index.clamp(0.0, math.max(0.0, lastIndex)).toDouble();
    _value = clamped;
    _target = clamped;
    _posTarget = clamped;
    _posVel = 0.0;
    notifyListeners();
  }

  void _triggerShrink() {
    _pendingShrink = false;
    _handoffElapsed = 0.0;

    _pressTarget = 0.0;
    _pressResp = _kPressOutResponse;
    _pressDamp = _kPressOutDamping;

    _growXTarget = 0.0;
    _growXResp = _kGrowXOutResponse;
    _growXDamp = _kGrowXOutDamping;

    _growYTarget = 0.0;
    _growYResp = _kGrowYOutResponse;
    _growYDamp = _kGrowYOutDamping;

    _barTarget = 0.0;
    _barResp = _kBarOutResponse;
    _barDamp = _kBarOutDamping;
  }

  /// Advances all spring channels by [rawDt] seconds.
  ///
  /// Returns `true` if another frame tick is needed, or `false` once all
  /// channels have fully converged so the caller can stop its `Ticker`.
  bool stepFrame(double rawDt) {
    if (reduceMotion) {
      return false;
    }
    final dt = rawDt.clamp(0.0001, 0.05);
    final prevPos = _value;
    var active = false;

    if (stepHarmonicSpring(
      current: _value,
      velocity: _posVel,
      target: _posTarget,
      response: _posResp,
      dampingRatio: _posDamp,
      dt: dt,
      threshold: _kUnitThreshold,
      out: _stepOut,
    )) {
      active = true;
    }
    _value = _stepOut[0];
    _posVel = _stepOut[1];

    // Release Handoff: wait until the gliding droplet approaches the target
    // slot (or the short safety cap elapses) before shrinking back into the bar.
    if (_pendingShrink) {
      _handoffElapsed += dt;
      if ((_value - _posTarget).abs() <= _kReleaseHandoffDistance ||
          _handoffElapsed >= _kReleaseHandoffMaxSeconds) {
        _triggerShrink();
      }
      active = true;
    }

    if (stepHarmonicSpring(
      current: _pressProgress,
      velocity: _pressVel,
      target: _pressTarget,
      response: _pressResp,
      dampingRatio: _pressDamp,
      dt: dt,
      threshold: _kUnitThreshold,
      out: _stepOut,
    )) {
      active = true;
    }
    _pressProgress = _stepOut[0];
    _pressVel = _stepOut[1];

    if (stepHarmonicSpring(
      current: _growX,
      velocity: _growXVel,
      target: _growXTarget,
      response: _growXResp,
      dampingRatio: _growXDamp,
      dt: dt,
      threshold: _kUnitThreshold,
      out: _stepOut,
    )) {
      active = true;
    }
    _growX = _stepOut[0];
    _growXVel = _stepOut[1];

    if (stepHarmonicSpring(
      current: _growY,
      velocity: _growYVel,
      target: _growYTarget,
      response: _growYResp,
      dampingRatio: _growYDamp,
      dt: dt,
      threshold: _kUnitThreshold,
      out: _stepOut,
    )) {
      active = true;
    }
    _growY = _stepOut[0];
    _growYVel = _stepOut[1];

    if (stepHarmonicSpring(
      current: _barProgress,
      velocity: _barVel,
      target: _barTarget,
      response: _barResp,
      dampingRatio: _barDamp,
      dt: dt,
      threshold: _kUnitThreshold,
      out: _stepOut,
    )) {
      active = true;
    }
    _barProgress = _stepOut[0];
    _barVel = _stepOut[1];

    if (stepHarmonicSpring(
      current: _panValue,
      velocity: _panVel,
      target: _panTarget,
      response: _panResp,
      dampingRatio: _panDamp,
      dt: dt,
      threshold: _kPixelThreshold,
      out: _stepOut,
    )) {
      active = true;
    }
    _panValue = _stepOut[0];
    _panVel = _stepOut[1];

    if (stepHarmonicSpring(
      current: _glowProgress,
      velocity: _glowVel,
      target: _glowTarget,
      response: _glowResp,
      dampingRatio: _glowDamp,
      dt: dt,
      threshold: _kUnitThreshold,
      out: _stepOut,
    )) {
      active = true;
    }
    _glowProgress = _stepOut[0];
    _glowVel = _stepOut[1];

    if (stepHarmonicSpring(
      current: _glowScale,
      velocity: _glowScaleVel,
      target: _glowScaleTarget,
      response: _glowScaleResp,
      dampingRatio: _glowScaleDamp,
      dt: dt,
      threshold: _kUnitThreshold,
      out: _stepOut,
    )) {
      active = true;
    }
    _glowScale = _stepOut[0];
    _glowScaleVel = _stepOut[1];

    if (stepHarmonicSpring(
      current: _glowX,
      velocity: _glowXVel,
      target: _glowXTarget,
      response: _kPosFollowResponse,
      dampingRatio: _kPosFollowDamping,
      dt: dt,
      threshold: _kPixelThreshold,
      out: _stepOut,
    )) {
      active = true;
    }
    _glowX = _stepOut[0];
    _glowXVel = _stepOut[1];

    // Instantaneous speed in thousands of dp/s drives the low-damping jelly
    // stretch oscillator, producing authentic squash-and-stretch wobble on stops.
    final speed = ((_value - prevPos).abs() * unitDp / dt) / 1000.0;
    final settlingStretch = !_held && speed < 0.06;
    final stretchResp =
        settlingStretch ? _kStretchSettleResponse : _kStretchActiveResponse;
    final stretchDamp =
        settlingStretch ? _kStretchSettleDamping : _kStretchActiveDamping;

    if (stepHarmonicSpring(
          current: _stretch,
          velocity: _stretchVel,
          target: speed,
          response: stretchResp,
          dampingRatio: stretchDamp,
          dt: dt,
          threshold: _kStretchThreshold,
          out: _stepOut,
        ) ||
        speed > 1e-3) {
      active = true;
    }
    _stretch = _stepOut[0];
    _stretchVel = _stepOut[1];

    notifyListeners();
    return active;
  }
}
