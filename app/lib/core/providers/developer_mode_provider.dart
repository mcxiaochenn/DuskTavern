import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// SharedPreferences key persisting whether hidden Developer Options are shown.
const String kDeveloperModeEnabledKey = 'settings.developer_mode.enabled';

/// Hand-written Riverpod 3.x notifier toggling hidden Developer Options.
///
/// Defaults to `false` so regular users see a clean Settings screen without
/// runtime/heartbeat diagnostic panels. Unlocked via 7 consecutive taps on
/// the version number in AboutScreen.
class DeveloperModeNotifier extends Notifier<bool> {
  @override
  bool build() {
    final prefs = ref.watch(sharedPreferencesProvider);
    return prefs?.getBool(kDeveloperModeEnabledKey) ?? false;
  }

  Future<void> setEnabled(bool enabled) async {
    if (state == enabled) {
      return;
    }
    state = enabled;
    final prefs = ref.read(sharedPreferencesProvider);
    await prefs?.setBool(kDeveloperModeEnabledKey, enabled);
    recordClientAuditLog(
      ref,
      category: 'system',
      action: 'toggle_developer_mode',
      summary: enabled ? '开启开发者选项' : '关闭开发者选项',
      changedFields: const <String>['developer_mode'],
    );
  }
}

/// Global provider controlling visibility of the hidden Developer Options menu.
final developerModeProvider = NotifierProvider<DeveloperModeNotifier, bool>(
  DeveloperModeNotifier.new,
);
