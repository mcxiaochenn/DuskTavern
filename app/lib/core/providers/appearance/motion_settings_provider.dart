import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_motion.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

const String kMotionLevelKey = 'appearance.motion_level';
const String kBackGestureModeKey = 'appearance.back_gesture_mode';
const String kSwipeBackZoneKey = 'appearance.swipe_back_zone';

@immutable
class MotionSettings {
  const MotionSettings({
    this.level = MotionLevel.full,
    this.backGesture = BackGestureMode.iosSwipe,
    this.swipeZone = SwipeBackZone.edge,
  });

  final MotionLevel level;
  final BackGestureMode backGesture;
  final SwipeBackZone swipeZone;

  MotionSettings copyWith({
    MotionLevel? level,
    BackGestureMode? backGesture,
    SwipeBackZone? swipeZone,
  }) {
    return MotionSettings(
      level: level ?? this.level,
      backGesture: backGesture ?? this.backGesture,
      swipeZone: swipeZone ?? this.swipeZone,
    );
  }

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        other is MotionSettings &&
            runtimeType == other.runtimeType &&
            level == other.level &&
            backGesture == other.backGesture &&
            swipeZone == other.swipeZone;
  }

  @override
  int get hashCode => Object.hash(level, backGesture, swipeZone);
}

class MotionSettingsNotifier extends Notifier<MotionSettings> {
  @override
  MotionSettings build() {
    final prefs = ref.watch(sharedPreferencesProvider);
    if (prefs == null) {
      return const MotionSettings();
    }
    return MotionSettings(
      level: MotionLevel.values.firstWhere(
        (e) => e.name == prefs.getString(kMotionLevelKey),
        orElse: () => MotionLevel.full,
      ),
      backGesture: BackGestureMode.values.firstWhere(
        (e) => e.name == prefs.getString(kBackGestureModeKey),
        orElse: () => BackGestureMode.iosSwipe,
      ),
      swipeZone: SwipeBackZone.values.firstWhere(
        (e) => e.name == prefs.getString(kSwipeBackZoneKey),
        orElse: () => SwipeBackZone.edge,
      ),
    );
  }

  Future<void> setLevel(MotionLevel level) async {
    state = state.copyWith(level: level);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kMotionLevelKey, level.name);
  }

  Future<void> setBackGesture(BackGestureMode mode) async {
    state = state.copyWith(backGesture: mode);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kBackGestureModeKey, mode.name);
  }

  Future<void> setSwipeZone(SwipeBackZone zone) async {
    state = state.copyWith(swipeZone: zone);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kSwipeBackZoneKey, zone.name);
  }
}

final motionSettingsProvider =
    NotifierProvider<MotionSettingsNotifier, MotionSettings>(
      MotionSettingsNotifier.new,
    );
