import 'dart:io';

import 'package:dusk_tavern/src/rust/api/lifecycle.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:path_provider/path_provider.dart';

/// Semantic application version aligned with `pubspec.yaml` and `dusk_core`.
const String kAppVersion = '0.2.0';

/// Build number injected by CI via `--dart-define=DUSK_BUILD_NUMBER=<git commit count>`.
const String kAppBuildNumber = String.fromEnvironment(
  'DUSK_BUILD_NUMBER',
  defaultValue: '71',
);

/// Short Git commit SHA injected by CI via `--dart-define=DUSK_GIT_SHA=<sha>`.
const String kAppGitSha = String.fromEnvironment(
  'DUSK_GIT_SHA',
  defaultValue: '',
);

/// Release channel injected by CI (`release` / `prerelease` / `canary` / `dev`).
const String kAppBuildChannel = String.fromEnvironment(
  'DUSK_BUILD_CHANNEL',
  defaultValue: 'dev',
);

/// Default EdgeOne / Pages update mirror base URL injected by CI via
/// `--dart-define=DUSK_UPDATE_BASE_URL=https://...`.
const String kDefaultUpdateMirrorBaseUrl = String.fromEnvironment(
  'DUSK_UPDATE_BASE_URL',
  defaultValue: 'https://dusktavern.mcxiaochen.top',
);

/// GitHub repository slug (`owner/repo`) injected by CI via
/// `--dart-define=DUSK_GITHUB_REPO=owner/repo`.
const String kGithubRepository = String.fromEnvironment(
  'DUSK_GITHUB_REPO',
  defaultValue: 'mcxiaochenn/DuskTavern',
);

/// Formatted display version string for the About screen, e.g.
/// `0.1.1+72-a1b2c3d | release` or `0.1.1+71 | dev`.
String formatDisplayAppVersion() {
  final buildPart =
      kAppBuildNumber.trim().isEmpty ? '' : '+${kAppBuildNumber.trim()}';
  final shaPart = kAppGitSha.trim().isEmpty ? '' : '-${kAppGitSha.trim()}';
  final channel =
      kAppBuildChannel.trim().isEmpty ? 'dev' : kAppBuildChannel.trim();
  return '$kAppVersion$buildPart$shaPart | $channel';
}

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

  /// Retries full Rust core initialization after a previous startup failure.
  Future<CoreStatus> retryInit() async {
    ref.invalidateSelf();
    return future;
  }

  /// Refreshes runtime core status from Rust.
  ///
  /// If initial startup failed or the core is not yet initialized, falls back
  /// to [retryInit] so users can recover without restarting the app.
  Future<CoreStatus> refreshStatus() async {
    final current = state;
    if (current.isLoading) {
      return future;
    }
    final needsInit = switch (current) {
      AsyncError() => true,
      AsyncData(:final value) => !value.initialized,
      _ => false,
    };
    if (needsInit) {
      return retryInit();
    }
    final status = await getCoreStatus();
    if (ref.mounted) {
      state = AsyncData(status);
    }
    return status;
  }
}

/// Global provider exposing the initialized Rust core status.
final coreStatusProvider =
    AsyncNotifierProvider<CoreStatusNotifier, CoreStatus>(
      CoreStatusNotifier.new,
    );

/// Ensures the Rust core is initialized before executing a repository refresh.
///
/// When [coreStatusProvider] is in an error or uninitialized state (e.g. after
/// a transient startup failure), this retries `initCore` first so screen "重试"
/// buttons recover cleanly. Callers MUST check `ref.mounted` after awaiting
/// this function because `retryInit()` invalidates dependent providers.
Future<CoreStatus> ensureCoreReadyForRefresh(Ref ref) async {
  final current = ref.read(coreStatusProvider);
  final needsInit = switch (current) {
    AsyncError() => true,
    AsyncData(:final value) => !value.initialized,
    _ => false,
  };
  if (needsInit) {
    return ref.read(coreStatusProvider.notifier).retryInit();
  }
  return ref.read(coreStatusProvider.future);
}

/// Safe wrapper around FRB-generated [heartbeatStream].
///
/// Validates inputs synchronously before invoking native code because FRB
/// v2.11.1 `StreamSink` bindings discard outer task `Future` errors via
/// `unawaited(...)`.
///
/// - [maxTicks] == `0` streams continuously until cancelled or disconnected.
/// - [maxTicks] > `0` completes cleanly after emitting [maxTicks] events.
Stream<CoreHeartbeat> watchHeartbeat({
  required int intervalMs,
  int maxTicks = 0,
  Stream<CoreHeartbeat> Function({
    required BigInt intervalMs,
    required int maxTicks,
  })?
  streamFactory,
}) {
  if (intervalMs <= 0) {
    return Stream<CoreHeartbeat>.error(
      const DuskError(
        code: DuskErrorCode.invalidInput,
        messageKey: 'error.heartbeat.invalid_interval',
        detail: 'intervalMs must be greater than 0',
        retryable: false,
      ),
    );
  }
  if (maxTicks < 0) {
    return Stream<CoreHeartbeat>.error(
      const DuskError(
        code: DuskErrorCode.invalidInput,
        messageKey: 'error.heartbeat.invalid_max_ticks',
        detail: 'maxTicks must be greater than or equal to 0',
        retryable: false,
      ),
    );
  }

  final factory = streamFactory ?? heartbeatStream;
  return factory(intervalMs: BigInt.from(intervalMs), maxTicks: maxTicks);
}
