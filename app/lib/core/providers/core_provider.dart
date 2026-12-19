import 'dart:io';

import 'package:dusk_tavern/src/rust/api/lifecycle.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:path_provider/path_provider.dart';

/// Current application version passed into `dusk_core` during initialization.
const String kAppVersion = '0.1.0';

/// Hand-written Riverpod 3.x notifier managing the Rust core lifecycle status.
///
/// In pure Dart VM tests (where native dynamic libraries are not loaded),
/// override [coreStatusProvider] via `ProviderScope(overrides: [...])`.
class CoreStatusNotifier extends AsyncNotifier<CoreStatus> {
  @override
  Future<CoreStatus> build() async {
    final supportDir = await getApplicationSupportDirectory();
    final sep = Platform.pathSeparator;
    final config = CoreInitConfig(
      vaultDir: '${supportDir.path}${sep}vault',
      localDir: '${supportDir.path}${sep}local',
      deviceId: '',
      appVersion: kAppVersion,
    );
    return initCore(config: config);
  }

  /// Refreshes runtime core status from Rust.
  Future<CoreStatus> refreshStatus() async {
    final status = await getCoreStatus();
    state = AsyncData(status);
    return status;
  }
}

/// Global provider exposing the initialized Rust core status.
final coreStatusProvider =
    AsyncNotifierProvider<CoreStatusNotifier, CoreStatus>(
      CoreStatusNotifier.new,
    );
