import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

const MethodChannel _platformChannel = MethodChannel(
  'top.mcxiaochen.dusktavern/platform',
);

/// Device & OS metadata shown on the About screen without external plugins.
@immutable
class DeviceEnvironmentInfo {
  const DeviceEnvironmentInfo({
    required this.deviceModel,
    required this.osName,
    required this.osVersion,
    required this.osBuild,
  });

  final String deviceModel;
  final String osName;
  final String osVersion;
  final String osBuild;
}

/// Network transport type reported by the host OS.
enum NetworkTransportType { wifi, ethernet, cellular, none, unknown }

/// Abstract platform bridge for device info, launcher icons, APK install,
/// network transport checks, and opening external HTTPS links.
abstract class PlatformBridge {
  Future<DeviceEnvironmentInfo> getDeviceInfo();
  Future<bool> openExternalUrl(String url);
  Future<String?> getLauncherIcon();
  Future<bool> setLauncherIcon(String variant);
  Future<bool> canInstallPackages();
  Future<bool> openInstallPermissionSettings();
  Future<bool> installApk(String path);
  Future<NetworkTransportType> getNetworkTransport();
}

/// Production [PlatformBridge] backed by native Android `MethodChannel` and
/// desktop OS launchers, requiring zero third-party plugins.
class NativePlatformBridge implements PlatformBridge {
  const NativePlatformBridge();

  @override
  Future<DeviceEnvironmentInfo> getDeviceInfo() async {
    if (!kIsWeb && Platform.isAndroid) {
      try {
        final map = await _platformChannel.invokeMapMethod<String, dynamic>(
          'getDeviceInfo',
        );
        if (map != null) {
          final model = (map['deviceModel'] as String?)?.trim();
          final androidVer = (map['osVersion'] as String?)?.trim();
          final osBuild = (map['osBuild'] as String?)?.trim();
          return DeviceEnvironmentInfo(
            deviceModel:
                (model != null && model.isNotEmpty) ? model : 'Android 设备',
            osName: 'Android 版本',
            osVersion:
                (androidVer != null && androidVer.isNotEmpty)
                    ? androidVer
                    : '未知',
            osBuild: (osBuild != null && osBuild.isNotEmpty) ? osBuild : '未知',
          );
        }
      } catch (_) {
        // Fall through to generic Dart Platform info.
      }
    }

    if (kIsWeb) {
      return const DeviceEnvironmentInfo(
        deviceModel: 'Web 浏览器',
        osName: '运行环境',
        osVersion: 'Web',
        osBuild: 'Browser',
      );
    }

    final osLabel = switch (Platform.operatingSystem) {
      'windows' => 'Windows',
      'linux' => 'Linux',
      'macos' => 'macOS',
      'android' => 'Android',
      'ios' => 'iOS',
      final other => other,
    };
    final host = Platform.localHostname.trim();
    return DeviceEnvironmentInfo(
      deviceModel: host.isEmpty ? '$osLabel 桌面端' : host,
      osName: '操作系统',
      osVersion: osLabel,
      osBuild: Platform.operatingSystemVersion.trim(),
    );
  }

  @override
  Future<bool> openExternalUrl(String rawUrl) async {
    final uri = Uri.tryParse(rawUrl.trim());
    if (uri == null || (uri.scheme != 'https' && uri.scheme != 'http')) {
      return false;
    }
    final normalized = uri.toString();

    if (!kIsWeb && Platform.isAndroid) {
      try {
        final opened = await _platformChannel.invokeMethod<bool>(
          'openExternalUrl',
          <String, String>{'url': normalized},
        );
        return opened ?? false;
      } catch (_) {
        return false;
      }
    }

    if (!kIsWeb && Platform.isWindows) {
      try {
        final res = await Process.run('rundll32', <String>[
          'url.dll,FileProtocolHandler',
          normalized,
        ]);
        return res.exitCode == 0;
      } catch (_) {
        return false;
      }
    }

    if (!kIsWeb && Platform.isLinux) {
      try {
        final res = await Process.run('xdg-open', <String>[normalized]);
        return res.exitCode == 0;
      } catch (_) {
        return false;
      }
    }

    if (!kIsWeb && Platform.isMacOS) {
      try {
        final res = await Process.run('open', <String>[normalized]);
        return res.exitCode == 0;
      } catch (_) {
        return false;
      }
    }

    return false;
  }

  @override
  Future<String?> getLauncherIcon() async {
    if (kIsWeb || !Platform.isAndroid) return 'dark';
    try {
      return await _platformChannel.invokeMethod<String>('getLauncherIcon');
    } catch (_) {
      return null;
    }
  }

  @override
  Future<bool> setLauncherIcon(String variant) async {
    if (kIsWeb || !Platform.isAndroid) return false;
    try {
      final ok = await _platformChannel.invokeMethod<bool>(
        'setLauncherIcon',
        <String, String>{'variant': variant},
      );
      return ok ?? false;
    } catch (_) {
      return false;
    }
  }

  @override
  Future<bool> canInstallPackages() async {
    if (kIsWeb || !Platform.isAndroid) return false;
    try {
      final ok = await _platformChannel.invokeMethod<bool>(
        'canInstallPackages',
      );
      return ok ?? false;
    } catch (_) {
      return false;
    }
  }

  @override
  Future<bool> openInstallPermissionSettings() async {
    if (kIsWeb || !Platform.isAndroid) return false;
    try {
      final ok = await _platformChannel.invokeMethod<bool>(
        'openInstallPermissionSettings',
      );
      return ok ?? false;
    } catch (_) {
      return false;
    }
  }

  @override
  Future<bool> installApk(String path) async {
    if (kIsWeb || !Platform.isAndroid) return false;
    try {
      final ok = await _platformChannel.invokeMethod<bool>(
        'installApk',
        <String, String>{'path': path},
      );
      return ok ?? false;
    } catch (_) {
      return false;
    }
  }

  @override
  Future<NetworkTransportType> getNetworkTransport() async {
    if (kIsWeb) return NetworkTransportType.wifi;
    if (!Platform.isAndroid) {
      // Desktop hosts are treated as unmetered broadband by default.
      return NetworkTransportType.ethernet;
    }
    try {
      final raw = await _platformChannel.invokeMethod<String>(
        'getNetworkTransport',
      );
      return switch (raw) {
        'wifi' => NetworkTransportType.wifi,
        'ethernet' => NetworkTransportType.ethernet,
        'cellular' => NetworkTransportType.cellular,
        'none' => NetworkTransportType.none,
        _ => NetworkTransportType.unknown,
      };
    } catch (_) {
      return NetworkTransportType.unknown;
    }
  }
}

/// Overridable platform bridge provider (mockable in pure Dart Widget tests).
final platformBridgeProvider = Provider<PlatformBridge>((ref) {
  return const NativePlatformBridge();
});

/// Async provider loading device & OS info for the About screen.
final deviceInfoProvider = FutureProvider<DeviceEnvironmentInfo>((ref) {
  final bridge = ref.watch(platformBridgeProvider);
  return bridge.getDeviceInfo();
});
