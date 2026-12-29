import 'dart:io';

import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/api/update.dart' as rust_update;
import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

const String kUpdateChannelKey = 'update.channel';
const String kUpdateAutoCheckKey = 'update.auto_check';
const String kUpdateLastCheckedAtKey = 'update.last_checked_ms';
const String kUpdateIgnoredTagKey = 'update.ignored_tag';
const int kUpdateCheckIntervalMs = 12 * 3600 * 1000;

abstract class UpdateRepository {
  Future<UpdateCheckResultDto> checkForUpdate(UpdateCheckRequestDto req);
  Stream<UpdateDownloadProgressDto> streamDownload(UpdateAssetDto asset);
}

class RustUpdateRepository implements UpdateRepository {
  @override
  Future<UpdateCheckResultDto> checkForUpdate(UpdateCheckRequestDto req) =>
      rust_update.checkForUpdate(req: req);

  @override
  Stream<UpdateDownloadProgressDto> streamDownload(UpdateAssetDto asset) =>
      rust_update.streamDownloadUpdate(asset: asset);
}

final updateRepositoryProvider = Provider<UpdateRepository>(
  (ref) => RustUpdateRepository(),
);

@immutable
class UpdateSettings {
  const UpdateSettings({
    this.channel = UpdateChannelDto.stable,
    this.autoCheck = true,
    this.ignoredTag,
  });

  final UpdateChannelDto channel;
  final bool autoCheck;
  final String? ignoredTag;

  UpdateSettings copyWith({
    UpdateChannelDto? channel,
    bool? autoCheck,
    String? ignoredTag,
    bool clearIgnored = false,
  }) {
    return UpdateSettings(
      channel: channel ?? this.channel,
      autoCheck: autoCheck ?? this.autoCheck,
      ignoredTag: clearIgnored ? null : (ignoredTag ?? this.ignoredTag),
    );
  }

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        other is UpdateSettings &&
            runtimeType == other.runtimeType &&
            channel == other.channel &&
            autoCheck == other.autoCheck &&
            ignoredTag == other.ignoredTag;
  }

  @override
  int get hashCode => Object.hash(channel, autoCheck, ignoredTag);
}

class UpdateSettingsNotifier extends Notifier<UpdateSettings> {
  @override
  UpdateSettings build() {
    final prefs = ref.watch(sharedPreferencesProvider);
    final defaultChannel =
        kAppBuildChannel == 'release'
            ? UpdateChannelDto.stable
            : UpdateChannelDto.dev;
    if (prefs == null) {
      return UpdateSettings(channel: defaultChannel);
    }
    final chRaw = prefs.getString(kUpdateChannelKey);
    final channel =
        chRaw == 'dev'
            ? UpdateChannelDto.dev
            : chRaw == 'stable'
            ? UpdateChannelDto.stable
            : defaultChannel;
    return UpdateSettings(
      channel: channel,
      autoCheck: prefs.getBool(kUpdateAutoCheckKey) ?? true,
      ignoredTag: prefs.getString(kUpdateIgnoredTagKey),
    );
  }

  Future<void> setChannel(UpdateChannelDto channel) async {
    if (state.channel == channel) return;
    state = state.copyWith(channel: channel);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kUpdateChannelKey, channel.name);
    if (!ref.mounted) return;
    ref.read(updateCheckProvider.notifier).clearResult();
  }

  Future<void> setAutoCheck(bool enabled) async {
    if (state.autoCheck == enabled) return;
    state = state.copyWith(autoCheck: enabled);
    await ref
        .read(sharedPreferencesProvider)
        ?.setBool(kUpdateAutoCheckKey, enabled);
  }

  Future<void> ignoreTag(String tag) async {
    state = state.copyWith(ignoredTag: tag);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kUpdateIgnoredTagKey, tag);
  }
}

final updateSettingsProvider =
    NotifierProvider<UpdateSettingsNotifier, UpdateSettings>(
      UpdateSettingsNotifier.new,
    );

class UpdateCheckNotifier extends AsyncNotifier<UpdateCheckResultDto?> {
  int _checkGeneration = 0;

  @override
  Future<UpdateCheckResultDto?> build() async => null;

  void clearResult() {
    _checkGeneration += 1;
    state = const AsyncData<UpdateCheckResultDto?>(null);
  }

  static (String, String) _platformAndArch() {
    if (kIsWeb) return ('web', 'wasm');
    if (Platform.isAndroid) return ('android', 'arm64');
    if (Platform.isWindows) return ('windows', 'x64');
    if (Platform.isLinux) return ('linux', 'x64');
    return (Platform.operatingSystem, 'unknown');
  }

  Future<UpdateCheckResultDto?> checkNow({bool force = true}) async {
    final settings = ref.read(updateSettingsProvider);
    final prefs = ref.read(sharedPreferencesProvider);
    if (!force) {
      if (!settings.autoCheck) return null;
      final last = prefs?.getInt(kUpdateLastCheckedAtKey) ?? 0;
      if (DateTime.now().millisecondsSinceEpoch - last <
          kUpdateCheckIntervalMs) {
        return null;
      }
    }

    final gen = ++_checkGeneration;
    final requestedChannel = settings.channel;
    if (force) {
      state = const AsyncLoading<UpdateCheckResultDto?>();
    }
    final (platform, arch) = _platformAndArch();
    final localBuild = int.tryParse(kAppBuildNumber.trim()) ?? 0;
    try {
      final result = await ref
          .read(updateRepositoryProvider)
          .checkForUpdate(
            UpdateCheckRequestDto(
              channel: requestedChannel,
              localVersion: kAppVersion,
              localBuild: BigInt.from(localBuild),
              platform: platform,
              arch: arch,
            ),
          );
      if (!ref.mounted ||
          gen != _checkGeneration ||
          ref.read(updateSettingsProvider).channel != requestedChannel) {
        return null;
      }
      await prefs?.setInt(
        kUpdateLastCheckedAtKey,
        DateTime.now().millisecondsSinceEpoch,
      );
      if (!ref.mounted || gen != _checkGeneration) {
        return result;
      }
      state = AsyncData<UpdateCheckResultDto?>(result);
      return result;
    } catch (err, st) {
      if (!ref.mounted || gen != _checkGeneration) {
        return null;
      }
      if (!force) {
        logSilentDiagnostic(
          ref,
          category: 'system',
          action: 'auto_check_update',
          detail: '启动静默检查更新失败：$err',
          outcome: 'error',
        );
        return null;
      }
      state = AsyncError<UpdateCheckResultDto?>(err, st);
      rethrow;
    }
  }
}

final updateCheckProvider =
    AsyncNotifierProvider<UpdateCheckNotifier, UpdateCheckResultDto?>(
      UpdateCheckNotifier.new,
    );

final hasAvailableUpdateProvider = Provider<bool>((ref) {
  final settings = ref.watch(updateSettingsProvider);
  final check = ref.watch(updateCheckProvider);
  return switch (check) {
    AsyncData(:final value)
        when value != null &&
            value.hasUpdate &&
            value.channel == settings.channel =>
      value.latest?.tag != settings.ignoredTag,
    _ => false,
  };
});
