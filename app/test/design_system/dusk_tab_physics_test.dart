import 'package:dusk_tavern/design_system/motion/dusk_tab_physics.dart';
import 'package:flutter_test/flutter_test.dart';

void _advanceMillis(
  DuskTabPhysicsEngine engine,
  int totalMs, {
  int stepMs = 8,
}) {
  var remaining = totalMs;
  while (remaining > 0) {
    final dtMs = remaining < stepMs ? remaining : stepMs;
    engine.stepFrame(dtMs / 1000.0);
    remaining -= dtMs;
  }
}

void main() {
  group('DuskTabPhysicsEngine harmonic springs', () {
    test(
      'press rapidly inflates lens with decoupled X/Y jelly overshoot and settles cleanly on release',
      () {
        final engine = DuskTabPhysicsEngine(
          initialIndex: 1.0,
          lastIndex: 3.0,
          unitDp: 88.0,
        );
        addTearDown(engine.dispose);

        expect(engine.isSettled, isTrue);
        expect(engine.isLensActive, isFalse);

        engine.press(1.0, 140.0);
        expect(engine.isLensActive, isTrue);

        // Within 120ms, press intensity, X/Y growth, and whole-bar pop climb rapidly.
        _advanceMillis(engine, 120);
        expect(engine.pressProgress, greaterThan(0.80));
        expect(engine.growX, greaterThan(0.75));
        expect(engine.growY, greaterThan(0.72));
        expect(engine.barProgress, greaterThan(0.65));
        // Decoupled X/Y damping produces organic jelly phase offset.
        expect((engine.growX - engine.growY).abs(), greaterThan(0.01));

        // Peak overshoot past 1.0 for bouncy feel before settling.
        var maxGrowX = engine.growX;
        var maxBar = engine.barProgress;
        for (var i = 0; i < 30; i++) {
          engine.stepFrame(0.008);
          if (engine.growX > maxGrowX) maxGrowX = engine.growX;
          if (engine.barProgress > maxBar) maxBar = engine.barProgress;
        }
        expect(maxGrowX, greaterThan(1.01));
        expect(maxBar, greaterThan(1.02));

        // Releasing cleanly returns all channels to zero and reaches settled state.
        engine.release(1.0);
        _advanceMillis(engine, 1200);
        expect(engine.pressProgress, 0.0);
        expect(engine.growX, 0.0);
        expect(engine.growY, 0.0);
        expect(engine.barProgress, 0.0);
        expect(engine.panValue, 0.0);
        expect(engine.stretch, 0.0);
        expect(engine.value, 1.0);
        expect(engine.isLensActive, isFalse);
        expect(engine.isSettled, isTrue);
      },
    );

    test(
      'fast scrub followed by sudden stop generates low-damping jelly wobble before settling',
      () {
        final engine = DuskTabPhysicsEngine(
          initialIndex: 0.0,
          lastIndex: 3.0,
          unitDp: 90.0,
        );
        addTearDown(engine.dispose);

        engine.press(0.0, 45.0);
        _advanceMillis(engine, 40);

        // Rapid scrub across tabs excites positive stretch (horizontal elongation).
        var peakPositiveStretch = 0.0;
        for (var step = 1; step <= 12; step++) {
          final targetIdx = step * 0.22;
          engine.drag(targetIdx, step * 20.0, 45.0 + step * 20.0);
          engine.stepFrame(0.008);
          if (engine.stretch > peakPositiveStretch) {
            peakPositiveStretch = engine.stretch;
          }
        }
        expect(peakPositiveStretch, greaterThan(0.25));
        expect(lensStretchScaleX(peakPositiveStretch), greaterThan(1.03));
        expect(lensStretchScaleY(peakPositiveStretch), lessThan(0.96));
        expect(engine.barShift, greaterThan(2.0));

        // Hold still abruptly: underdamped stretch must rebound negative (squash).
        var minNegativeStretch = 0.0;
        for (var i = 0; i < 60; i++) {
          engine.stepFrame(0.008);
          if (engine.stretch < minNegativeStretch) {
            minNegativeStretch = engine.stretch;
          }
        }
        expect(minNegativeStretch, lessThan(-0.04));

        // Release and settle completely.
        engine.release(3.0);
        _advanceMillis(engine, 1400);
        expect(engine.value, 3.0);
        expect(engine.stretch, 0.0);
        expect(engine.barShift, 0.0);
        expect(engine.isSettled, isTrue);
      },
    );

    test(
      'edge overdrag applies smooth bounded tanh rubber-band and snaps back to endpoint',
      () {
        final engine = DuskTabPhysicsEngine(
          initialIndex: 0.0,
          lastIndex: 3.0,
          unitDp: 88.0,
        );
        addTearDown(engine.dispose);

        engine.press(0.0, 44.0);
        _advanceMillis(engine, 24);
        engine.drag(-0.5, -44.0, 0.0);
        _advanceMillis(engine, 180);
        expect(engine.value, lessThan(-0.10));
        expect(engine.value, greaterThanOrEqualTo(-kMaxEdgeOverdrag - 0.03));

        // Extreme left pull still stays strictly within soft rubber-band limit.
        engine.drag(-3.0, -264.0, -220.0);
        _advanceMillis(engine, 180);
        expect(engine.value, lessThan(-0.20));
        expect(engine.value, greaterThanOrEqualTo(-kMaxEdgeOverdrag - 0.03));
        expect(engine.barShift, lessThan(-4.0));
        expect(engine.barShift, greaterThanOrEqualTo(-kBarMaxDragShift));

        engine.release(0.0);
        _advanceMillis(engine, 1200);
        expect(engine.value, 0.0);
        expect(engine.barShift, 0.0);
        expect(engine.isSettled, isTrue);
      },
    );

    test(
      'quick tap on distant tab uses Release Handoff to keep droplet inflated mid-flight',
      () {
        final engine = DuskTabPhysicsEngine(
          initialIndex: 0.0,
          lastIndex: 3.0,
          unitDp: 88.0,
        );
        addTearDown(engine.dispose);

        // Simulate a brief 24ms tap on tab 3 while resting at tab 0.
        engine.press(3.0, 310.0);
        _advanceMillis(engine, 24);
        engine.release(3.0);

        // Mid-flight (~64ms after release), lens stays inflated while gliding.
        _advanceMillis(engine, 64);
        expect(engine.isLensActive, isTrue);
        expect(engine.pressProgress, greaterThan(0.50));
        expect(engine.growX, greaterThan(0.50));
        expect(engine.value, greaterThan(0.5));
        expect(engine.value, lessThan(2.9));

        // After arrival, droplet shrinks cleanly and settles on tab 3.
        _advanceMillis(engine, 1300);
        expect(engine.value, 3.0);
        expect(engine.isLensActive, isFalse);
        expect(engine.isSettled, isTrue);
      },
    );

    test(
      'reduceMotion snaps all transitions synchronously with no active loop',
      () {
        final engine = DuskTabPhysicsEngine(
          initialIndex: 0.0,
          lastIndex: 3.0,
          reduceMotion: true,
        );
        addTearDown(engine.dispose);

        engine.press(2.0, 200.0);
        expect(engine.value, 2.0);
        expect(engine.pressProgress, 1.0);
        expect(engine.stepFrame(0.016), isFalse);

        engine.release(2.0);
        expect(engine.value, 2.0);
        expect(engine.pressProgress, 0.0);
        expect(engine.isLensActive, isFalse);
        expect(engine.isSettled, isTrue);
      },
    );
  });

  group('DuskTabDragTracker', () {
    test(
      'snaps initial touch to discrete slot, ignores slop jitter, and absorbs off-center bias smoothly',
      () {
        final tracker = DuskTabDragTracker();
        double indexAt(double x) => (x - 4.0) / 80.0 - 0.5;

        // Touch near right edge of slot 0 (raw index ~ +0.35): snaps to 0.
        final initial = tracker.onDown(72.0, 4, indexAt);
        expect(initial, 0);
        expect(tracker.currentIndex, 0.0);
        expect(tracker.dragging, isFalse);

        // Micro-jitter within 4dp slop does not start dragging.
        expect(tracker.onMove(75.0, indexAt), isFalse);
        expect(tracker.dragging, isFalse);

        // Moving rightward beyond slop starts scrubbing without jumping backward.
        expect(tracker.onMove(84.0, indexAt), isTrue);
        expect(tracker.dragging, isTrue);
        expect(tracker.currentIndex, greaterThan(0.0));
        expect(tracker.currentIndex, lessThan(indexAt(84.0)));

        // After moving past handoff span, tracker catches up smoothly to finger.
        expect(tracker.onMove(140.0, indexAt), isTrue);
        expect(tracker.currentIndex, closeTo(indexAt(140.0), 0.12));
      },
    );
  });
}
