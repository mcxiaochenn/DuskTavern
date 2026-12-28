import 'package:dusk_tavern/core/platform/device_info_service.dart';
import 'package:dusk_tavern/core/providers/appearance/background_settings_provider.dart';
import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/design_system/motion/mochi_motion.dart';
import 'package:dusk_tavern/design_system/theme/dusk_palette.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_motion.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_liquid_tab_bar.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

class _NetworkMockBridge implements PlatformBridge {
  _NetworkMockBridge(this.transport);

  NetworkTransportType transport;

  @override
  Future<DeviceEnvironmentInfo> getDeviceInfo() async =>
      const DeviceEnvironmentInfo(
        deviceModel: 'Mock',
        osName: 'Android',
        osVersion: '16',
        osBuild: 'Test',
      );

  @override
  Future<bool> openExternalUrl(String url) async => true;

  @override
  Future<String?> getLauncherIcon() async => 'dark';

  @override
  Future<bool> setLauncherIcon(String variant) async => true;

  @override
  Future<bool> canInstallPackages() async => true;

  @override
  Future<bool> openInstallPermissionSettings() async => true;

  @override
  Future<bool> installApk(String path) async => true;

  @override
  Future<NetworkTransportType> getNetworkTransport() async => transport;
}

void main() {
  setUp(() {
    SharedPreferences.setMockInitialValues(<String, Object>{});
  });

  test('default color preset is renamed to 默认 and Monet presets meet AA', () {
    expect(kDuskSeedPresets.first.label, '默认');
    expect(kDuskSeedPresets.length, greaterThanOrEqualTo(12));

    for (final variant in DynamicSchemeVariant.values) {
      for (final contrast in MonetContrastLevel.values) {
        final dark = DuskPalette.fromSeed(
          const Color(0xFFE86C9B),
          Brightness.dark,
          variant: variant,
          contrastLevel: contrast,
        );
        expect(
          DuskPalette.contrastRatio(dark.textPrimary, dark.surfaceElevated1),
          greaterThanOrEqualTo(4.5),
        );
      }
    }
  });

  test(
    'glass defaults are 100% opacity, 12.0px blur, 80% refraction and Reset restores them',
    () async {
      final prefs = await SharedPreferences.getInstance();
      final container = ProviderContainer(
        overrides: [sharedPreferencesProvider.overrideWithValue(prefs)],
      );
      addTearDown(container.dispose);

      final initial = container.read(glassSettingsProvider);
      expect(initial.opacity, 1.0);
      expect(
        DuskGlassSurface.blurSigmaFor(
          GlassTier.standard,
          GlassQuality.full,
          blurStrength: initial.blurStrength,
        ),
        closeTo(12.0, 0.01),
      );
      expect(initial.refraction, 0.8);

      final notifier = container.read(glassSettingsProvider.notifier);
      await notifier.setOpacity(0.2);
      await notifier.setBlurStrength(0.9);
      await notifier.setRefraction(0.1);
      await notifier.setQuality(GlassQuality.balanced);

      await notifier.resetToDefaults();
      final reset = container.read(glassSettingsProvider);
      expect(reset.quality, GlassQuality.full);
      expect(reset.opacity, 1.0);
      expect(reset.refraction, 0.8);
      expect(
        DuskGlassSurface.blurSigmaFor(
          GlassTier.standard,
          GlassQuality.full,
          blurStrength: reset.blurStrength,
        ),
        closeTo(12.0, 0.01),
      );
    },
  );

  test(
    'Mochi and Material 3 UI styles hot-switch via ThemeSettingsNotifier',
    () async {
      final prefs = await SharedPreferences.getInstance();
      final container = ProviderContainer(
        overrides: [sharedPreferencesProvider.overrideWithValue(prefs)],
      );
      addTearDown(container.dispose);

      expect(container.read(themeSettingsProvider).uiStyle, UiStyleMode.mochi);
      await container
          .read(themeSettingsProvider.notifier)
          .setUiStyle(UiStyleMode.material3);
      expect(
        container.read(themeSettingsProvider).uiStyle,
        UiStyleMode.material3,
      );
    },
  );

  test('predictive back gesture is disabled by default', () async {
    final prefs = await SharedPreferences.getInstance();
    final container = ProviderContainer(
      overrides: [sharedPreferencesProvider.overrideWithValue(prefs)],
    );
    addTearDown(container.dispose);

    expect(
      container.read(motionSettingsProvider).backGesture,
      isNot(BackGestureMode.predictive),
    );
  });

  test(
    'background defaults off, has ACG presets, and prompts on cellular',
    () async {
      final prefs = await SharedPreferences.getInstance();
      final bridge = _NetworkMockBridge(NetworkTransportType.cellular);
      final container = ProviderContainer(
        overrides: [
          sharedPreferencesProvider.overrideWithValue(prefs),
          platformBridgeProvider.overrideWithValue(bridge),
        ],
      );
      addTearDown(container.dispose);

      final initial = container.read(backgroundSettingsProvider);
      expect(initial.source, BackgroundSource.none);
      expect(
        WallpaperApiPreset.loliApi.defaultUrl,
        'https://www.loliapi.com/acg/',
      );
      expect(WallpaperApiPreset.ypppApi.defaultUrl, 'https://api.yppp.net/api');

      final notifier = container.read(backgroundSettingsProvider.notifier);
      await notifier.setSource(BackgroundSource.apiDynamic);
      final askResult = await notifier.fetchApiWallpaper();
      expect(askResult.outcome, WallpaperFetchOutcome.requiresNonWifiConsent);

      await notifier.setNonWifiPolicy(NonWifiWallpaperPolicy.wifiOnly);
      final wifiOnlyResult = await notifier.fetchApiWallpaper();
      expect(wifiOnlyResult.outcome, WallpaperFetchOutcome.usedCacheWifiOnly);
    },
  );

  testWidgets('DuskLiquidTabBar supports tap and drag scrubbing across tabs', (
    tester,
  ) async {
    var selected = 0;
    const destinations = <DuskTabDestination>[
      DuskTabDestination(
        label: '角色',
        icon: Icons.style_outlined,
        selectedIcon: Icons.style,
        keyName: 'tab_0',
      ),
      DuskTabDestination(
        label: '对话',
        icon: Icons.chat_bubble_outline,
        selectedIcon: Icons.chat_bubble,
        keyName: 'tab_1',
      ),
      DuskTabDestination(
        label: '世界书',
        icon: Icons.menu_book_outlined,
        selectedIcon: Icons.menu_book,
        keyName: 'tab_2',
      ),
      DuskTabDestination(
        label: '设置',
        icon: Icons.tune_outlined,
        selectedIcon: Icons.tune,
        keyName: 'tab_3',
      ),
    ];

    await tester.pumpWidget(
      MaterialApp(
        theme: DuskTheme.dark(),
        home: Scaffold(
          body: Center(
            child: SizedBox(
              width: 360,
              child: StatefulBuilder(
                builder: (context, setState) {
                  return DuskLiquidTabBar(
                    destinations: destinations,
                    currentIndex: selected,
                    quality: GlassQuality.lowOverhead,
                    isLight: false,
                    onSelect: (idx) => setState(() => selected = idx),
                  );
                },
              ),
            ),
          ),
        ),
      ),
    );

    await tester.tap(find.byKey(const Key('tab_2')));
    await tester.pumpAndSettle();
    expect(selected, 2);

    // Drag scrub across the bar towards the last tab.
    await tester.drag(find.byType(DuskLiquidTabBar), const Offset(160, 0));
    await tester.pumpAndSettle();
    expect(selected, 3);
  });

  testWidgets('MochiElasticTap triggers onTap on the very first single tap', (
    tester,
  ) async {
    var taps = 0;
    await tester.pumpWidget(
      MaterialApp(
        theme: DuskTheme.dark(uiStyle: UiStyleMode.mochi),
        home: Scaffold(
          body: Center(
            child: MochiElasticTap(
              onTap: () => taps++,
              child: Material(
                child: InkWell(
                  key: const Key('single_tap_target'),
                  onTap: () => taps++,
                  child: const SizedBox(width: 120, height: 48),
                ),
              ),
            ),
          ),
        ),
      ),
    );

    // Simulate a real finger press lasting a couple of frames before release
    // so the spring animation advances while the finger is down.
    final gesture = await tester.startGesture(
      tester.getCenter(find.byKey(const Key('single_tap_target'))),
    );
    await tester.pump(const Duration(milliseconds: 32));
    await gesture.up();
    await tester.pumpAndSettle();

    expect(taps, 1);
  });

  test(
    'DuskTheme makes both scaffoldBackgroundColor and canvasColor transparent when wallpaper is active',
    () {
      final darkWithBg = DuskTheme.dark(hasBackgroundImage: true);
      expect(darkWithBg.scaffoldBackgroundColor, Colors.transparent);
      expect(darkWithBg.canvasColor, Colors.transparent);

      final darkWithoutBg = DuskTheme.dark(hasBackgroundImage: false);
      expect(darkWithoutBg.scaffoldBackgroundColor, isNot(Colors.transparent));
      expect(darkWithoutBg.canvasColor, isNot(Colors.transparent));
    },
  );
}
