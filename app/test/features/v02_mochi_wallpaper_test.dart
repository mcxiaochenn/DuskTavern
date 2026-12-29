import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:dusk_tavern/core/platform/device_info_service.dart';
import 'package:dusk_tavern/core/providers/appearance/background_settings_provider.dart';
import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/design_system/motion/dusk_page_transitions.dart';
import 'package:dusk_tavern/design_system/motion/mochi_motion.dart';
import 'package:dusk_tavern/design_system/theme/dusk_palette.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_motion.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_background_canvas.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_scope.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_liquid_glass_box.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_liquid_tab_bar.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

class _FakeWallpaperFetcher extends WallpaperFetcher {
  _FakeWallpaperFetcher({this.gate});

  final Completer<void>? gate;
  int callCount = 0;
  final List<Uri> requestedUris = <Uri>[];
  final List<bool> portraitFlags = <bool>[];

  @override
  Future<Uint8List> fetchImageBytes(
    Uri uri, {
    bool preferPortrait = true,
    WallpaperProgressCallback? onProgress,
  }) async {
    callCount++;
    requestedUris.add(uri);
    portraitFlags.add(preferPortrait);
    onProgress?.call(0.25);
    if (gate != null && !gate!.isCompleted) {
      await gate!.future;
    }
    onProgress?.call(0.75);
    // Distinct payload size per call to test deduplication and file updates.
    final payload = Uint8List(200 + callCount * 17)
      ..fillRange(0, 200, callCount);
    onProgress?.call(1.0);
    return payload;
  }
}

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

Future<void> _waitUntil(
  bool Function() predicate, {
  Duration timeout = const Duration(seconds: 3),
}) async {
  final deadline = DateTime.now().add(timeout);
  while (!predicate()) {
    if (DateTime.now().isAfter(deadline)) {
      break;
    }
    await Future<void>.delayed(const Duration(milliseconds: 10));
  }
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
    'glass defaults are iOS-calibrated (80% translucency, 55% refraction) and Reset restores them',
    () async {
      final prefs = await SharedPreferences.getInstance();
      final container = ProviderContainer(
        overrides: [sharedPreferencesProvider.overrideWithValue(prefs)],
      );
      addTearDown(container.dispose);

      final initial = container.read(glassSettingsProvider);
      expect(initial.opacity, closeTo(0.80, 1e-6));
      expect(initial.blurStrength, closeTo(0.20, 1e-6));
      expect(
        DuskGlassSurface.liquidBlurSigmaFor(initial.opacity),
        closeTo(3.6, 0.01),
      );
      expect(
        DuskGlassSurface.blurSigmaFor(
          GlassTier.standard,
          GlassQuality.full,
          blurStrength: initial.blurStrength,
        ),
        closeTo(10.4, 0.01),
      );
      expect(initial.refraction, closeTo(0.55, 1e-6));

      final notifier = container.read(glassSettingsProvider.notifier);
      await notifier.setOpacity(0.2);
      expect(
        container.read(glassSettingsProvider).blurStrength,
        closeTo(0.80, 1e-6),
      );
      await notifier.setRefraction(0.1);
      await notifier.setQuality(GlassQuality.balanced);

      await notifier.resetToDefaults();
      final reset = container.read(glassSettingsProvider);
      expect(reset.quality, GlassQuality.full);
      expect(reset.opacity, closeTo(0.80, 1e-6));
      expect(reset.refraction, closeTo(0.55, 1e-6));
      expect(reset.blurStrength, closeTo(0.20, 1e-6));
    },
  );

  test(
    'legacy v1 glass defaults auto-migrate to v2 while preserving custom user choices',
    () async {
      SharedPreferences.setMockInitialValues(<String, Object>{
        kAppearanceGlassOpacityKey: 1.0,
        kAppearanceGlassBlurStrengthKey: 1.0 / 3.0,
        kAppearanceGlassRefractionKey: 0.80,
      });
      final legacyPrefs = await SharedPreferences.getInstance();
      final legacyContainer = ProviderContainer(
        overrides: [sharedPreferencesProvider.overrideWithValue(legacyPrefs)],
      );
      addTearDown(legacyContainer.dispose);

      final migrated = legacyContainer.read(glassSettingsProvider);
      expect(migrated.opacity, closeTo(GlassSettings.defaultOpacity, 1e-6));
      expect(
        migrated.refraction,
        closeTo(GlassSettings.defaultRefraction, 1e-6),
      );

      // Custom v1 values must not be overwritten.
      SharedPreferences.setMockInitialValues(<String, Object>{
        kAppearanceGlassOpacityKey: 0.45,
        kAppearanceGlassBlurStrengthKey: 0.50,
        kAppearanceGlassRefractionKey: 0.35,
      });
      final customPrefs = await SharedPreferences.getInstance();
      final customContainer = ProviderContainer(
        overrides: [sharedPreferencesProvider.overrideWithValue(customPrefs)],
      );
      addTearDown(customContainer.dispose);

      final preserved = customContainer.read(glassSettingsProvider);
      expect(preserved.opacity, closeTo(0.45, 1e-6));
      expect(preserved.refraction, closeTo(0.35, 1e-6));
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
        WallpaperApiPreset.loliApi.portraitUrl,
        'https://www.loliapi.com/acg/pe/',
      );
      expect(WallpaperApiPreset.ypppApi.portraitUrl, 'https://api.yppp.net/pe');
      expect(
        WallpaperFetcher.extractImageUrlFromJson(const <String, dynamic>{
          'code': '200',
          'acgurl': 'https://cdn.yppp.net/acg/pe/437.webp',
        }),
        'https://cdn.yppp.net/acg/pe/437.webp',
      );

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

  test(
    'predictive back transition uses transparent fallbackColor so wallpaper never flashes black',
    () {
      final theme = buildDuskPageTransitionsTheme(
        BackGestureMode.predictive,
        SwipeBackZone.edge,
        MotionLevel.full,
        uiStyle: UiStyleMode.mochi,
      );
      final androidBuilder = theme.builders[TargetPlatform.android];
      expect(androidBuilder, isA<PredictiveBackPageTransitionsBuilder>());
      expect(
        (androidBuilder! as PredictiveBackPageTransitionsBuilder).fallbackColor,
        Colors.transparent,
      );
    },
  );

  test(
    'first API fetch caches 2 portrait wallpapers and cold start rotates & prefetches next',
    () async {
      final tempDir = await Directory.systemTemp.createTemp('dusk_wp_test_');
      addTearDown(() async {
        if (await tempDir.exists()) {
          await tempDir.delete(recursive: true);
        }
      });

      final prefs = await SharedPreferences.getInstance();
      final bridge = _NetworkMockBridge(NetworkTransportType.wifi);
      final fetcher = _FakeWallpaperFetcher();

      final container1 = ProviderContainer(
        overrides: [
          sharedPreferencesProvider.overrideWithValue(prefs),
          platformBridgeProvider.overrideWithValue(bridge),
          wallpaperFetcherProvider.overrideWithValue(fetcher),
          wallpaperCacheDirProvider.overrideWithValue(() async => tempDir),
        ],
      );
      addTearDown(container1.dispose);

      final notifier1 = container1.read(backgroundSettingsProvider.notifier);
      final firstRes = await notifier1.fetchApiWallpaper(preferPortrait: true);
      expect(firstRes.outcome, WallpaperFetchOutcome.fetched);
      // Allow background prefetch of the 2nd wallpaper (incl. fsync) to settle.
      await _waitUntil(
        () =>
            container1
                .read(backgroundSettingsProvider)
                .prefetchedApiImagePath !=
            null,
      );

      final afterFirst = container1.read(backgroundSettingsProvider);
      expect(afterFirst.cachedApiImagePath, isNotNull);
      expect(afterFirst.prefetchedApiImagePath, isNotNull);
      expect(
        afterFirst.cachedApiImagePath,
        isNot(afterFirst.prefetchedApiImagePath),
      );
      expect(fetcher.callCount, 2);
      expect(fetcher.requestedUris.first.path, contains('/acg/pe'));
      expect(fetcher.portraitFlags, everyElement(isTrue));

      final prefetchedPath = afterFirst.prefetchedApiImagePath!;

      // Simulate next cold start in a fresh ProviderContainer.
      final container2 = ProviderContainer(
        overrides: [
          sharedPreferencesProvider.overrideWithValue(prefs),
          platformBridgeProvider.overrideWithValue(bridge),
          wallpaperFetcherProvider.overrideWithValue(fetcher),
          wallpaperCacheDirProvider.overrideWithValue(() async => tempDir),
        ],
      );
      addTearDown(container2.dispose);

      await container2
          .read(backgroundSettingsProvider.notifier)
          .onAppColdStart(preferPortrait: true);
      await _waitUntil(() {
        final next =
            container2.read(backgroundSettingsProvider).prefetchedApiImagePath;
        return next != null && next != prefetchedPath;
      });

      final afterColdStart = container2.read(backgroundSettingsProvider);
      // Promoted the prefetched wallpaper to active, then prefetched #3.
      expect(afterColdStart.cachedApiImagePath, prefetchedPath);
      expect(afterColdStart.prefetchedApiImagePath, isNotNull);
      expect(afterColdStart.prefetchedApiImagePath, isNot(prefetchedPath));
      expect(fetcher.callCount, 3);
    },
  );

  test(
    'cold start with empty prefetch keeps previous wallpaper and reports download progress',
    () async {
      final tempDir = await Directory.systemTemp.createTemp('dusk_wp_prog_');
      addTearDown(() async {
        if (await tempDir.exists()) {
          await tempDir.delete(recursive: true);
        }
      });

      final existingFile = File('${tempDir.path}/api_wallpaper_old.img');
      await existingFile.writeAsBytes(Uint8List(256));

      SharedPreferences.setMockInitialValues(<String, Object>{
        kBackgroundSourceKey: BackgroundSource.apiDynamic.name,
        kBackgroundCachedApiPathKey: existingFile.path,
        kBackgroundAutoRotateColdStartKey: true,
      });
      final prefs = await SharedPreferences.getInstance();
      final bridge = _NetworkMockBridge(NetworkTransportType.wifi);
      final gate = Completer<void>();
      final fetcher = _FakeWallpaperFetcher(gate: gate);

      final container = ProviderContainer(
        overrides: [
          sharedPreferencesProvider.overrideWithValue(prefs),
          platformBridgeProvider.overrideWithValue(bridge),
          wallpaperFetcherProvider.overrideWithValue(fetcher),
          wallpaperCacheDirProvider.overrideWithValue(() async => tempDir),
        ],
      );
      addTearDown(container.dispose);

      final observedStates = <WallpaperDownloadState>[];
      container.listen<WallpaperDownloadState>(
        wallpaperDownloadStateProvider,
        (_, next) => observedStates.add(next),
        fireImmediately: true,
      );

      final coldStartFuture = container
          .read(backgroundSettingsProvider.notifier)
          .onAppColdStart(preferPortrait: true);
      await _waitUntil(() {
        final s = container.read(wallpaperDownloadStateProvider);
        return s.isDownloading && (s.progress ?? 0) >= 0.25;
      });

      // While downloading, previous wallpaper stays active and progress is shown.
      expect(
        container.read(backgroundSettingsProvider).cachedApiImagePath,
        existingFile.path,
      );
      final midDownload = container.read(wallpaperDownloadStateProvider);
      expect(midDownload.isDownloading, isTrue);
      expect(midDownload.progress, closeTo(0.25, 0.01));

      gate.complete();
      await coldStartFuture;
      await _waitUntil(
        () =>
            container.read(backgroundSettingsProvider).prefetchedApiImagePath !=
            null,
      );

      // After completion, wallpaper swaps to the new file and overlay hides.
      expect(
        container.read(backgroundSettingsProvider).cachedApiImagePath,
        isNot(existingFile.path),
      );
      expect(
        container.read(wallpaperDownloadStateProvider).isDownloading,
        isFalse,
      );
      expect(
        observedStates.any((s) => s.isDownloading && s.progress == 0.75),
        isTrue,
      );
    },
  );

  testWidgets(
    'DuskBackgroundCanvas shows download progress overlay while fetching wallpaper',
    (tester) async {
      await tester.pumpWidget(
        ProviderScope(
          child: MaterialApp(
            theme: DuskTheme.dark(),
            home: Consumer(
              builder: (context, ref, _) {
                return DuskBackgroundCanvas(
                  child: Center(
                    child: TextButton(
                      onPressed: () {
                        ref
                            .read(wallpaperDownloadStateProvider.notifier)
                            .start(label: '正在获取新壁纸…');
                        ref
                            .read(wallpaperDownloadStateProvider.notifier)
                            .updateProgress(0.6);
                      },
                      child: const Text('trigger'),
                    ),
                  ),
                );
              },
            ),
          ),
        ),
      );

      expect(
        find.byKey(const Key('wallpaper_download_progress_overlay')),
        findsNothing,
      );
      await tester.tap(find.text('trigger'));
      await tester.pump();
      expect(
        find.byKey(const Key('wallpaper_download_progress_overlay')),
        findsOneWidget,
      );
      expect(find.text('正在获取新壁纸… 60%'), findsOneWidget);
    },
  );

  testWidgets(
    'DuskGlassSurface liquid mode uses analytical DuskLiquidGlassBox without mismatched outer clips',
    (tester) async {
      await tester.pumpWidget(
        MaterialApp(
          theme: DuskTheme.light(),
          home: Scaffold(
            body: DuskGlassScope(
              settings: const GlassSettings(
                style: GlassStyle.liquid,
                quality: GlassQuality.full,
              ),
              child: const Center(
                child: SizedBox(
                  width: 240,
                  height: 60,
                  child: DuskGlassSurface(
                    key: Key('liquid_pill_test'),
                    tier: GlassTier.standard,
                    isPill: true,
                    child: Center(child: Text('Liquid')),
                  ),
                ),
              ),
            ),
          ),
        ),
      );

      final liquidFinder = find.descendant(
        of: find.byKey(const Key('liquid_pill_test')),
        matching: find.byType(DuskLiquidGlassBox),
      );
      expect(liquidFinder, findsOneWidget);
      final liquidWidget = tester.widget<DuskLiquidGlassBox>(liquidFinder);
      expect(liquidWidget.isPill, isTrue);
      expect(liquidWidget.fake, isFalse);

      // No redundant outer ClipRRect/ClipPath wrapping DuskLiquidGlassBox.
      expect(
        find.ancestor(
          of: liquidFinder,
          matching: find.descendant(
            of: find.byKey(const Key('liquid_pill_test')),
            matching: find.byType(ClipRRect),
          ),
        ),
        findsNothing,
      );
      expect(
        find.ancestor(
          of: liquidFinder,
          matching: find.descendant(
            of: find.byKey(const Key('liquid_pill_test')),
            matching: find.byType(ClipPath),
          ),
        ),
        findsNothing,
      );
    },
  );

  testWidgets(
    'DuskLiquidTabBar inflates lens immediately on pointer-down (0ms), scrubs smoothly, and glides on tap',
    (tester) async {
      int selected = 0;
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
      ];

      await tester.pumpWidget(
        MaterialApp(
          theme: DuskTheme.dark(),
          home: Scaffold(
            body: Align(
              alignment: Alignment.bottomCenter,
              child: Padding(
                padding: const EdgeInsets.all(16),
                child: DuskGlassScope(
                  settings: const GlassSettings(
                    style: GlassStyle.liquid,
                    quality: GlassQuality.full,
                  ),
                  child: StatefulBuilder(
                    builder: (context, setState) {
                      return DuskLiquidTabBar(
                        destinations: destinations,
                        currentIndex: selected,
                        quality: GlassQuality.full,
                        isLight: false,
                        onSelect: (index) => setState(() => selected = index),
                      );
                    },
                  ),
                ),
              ),
            ),
          ),
        ),
      );

      // Resting state has no protruding lens.
      expect(find.byKey(const Key('tab_bar_liquid_lens')), findsNothing);

      // Immediate pointer-down inflates the lens within 80ms (no 500ms delay).
      final start = tester.getCenter(find.byKey(const Key('tab_0')));
      final end = tester.getCenter(find.byKey(const Key('tab_2')));
      final holdGesture = await tester.startGesture(start);
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 80));
      expect(find.byKey(const Key('tab_bar_liquid_lens')), findsOneWidget);

      // Scrub across from tab 0 to tab 2, then release.
      await holdGesture.moveTo(Offset((start.dx + end.dx) / 2, start.dy));
      await tester.pump(const Duration(milliseconds: 32));
      await holdGesture.moveTo(end);
      await tester.pump(const Duration(milliseconds: 32));
      await holdGesture.up();
      await tester.pumpAndSettle();

      expect(selected, 2);
      expect(find.byKey(const Key('tab_bar_liquid_lens')), findsNothing);

      // Quick single tap on distant tab 0 triggers Release Handoff lens glide.
      await tester.tap(find.byKey(const Key('tab_0')));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 48));
      expect(selected, 0);
      expect(find.byKey(const Key('tab_bar_liquid_lens')), findsOneWidget);

      await tester.pumpAndSettle();
      expect(find.byKey(const Key('tab_bar_liquid_lens')), findsNothing);
    },
  );

  test(
    'WallpaperFetcher enforces HTTPS, blocks loopback/private SSRF hosts, and checks image magic bytes',
    () {
      expect(
        () => WallpaperFetcher.validateSafeWallpaperUri(
          Uri.parse('https://cdn.example.com/acg/wallpaper.webp'),
        ),
        returnsNormally,
      );
      for (final unsafe in const <String>[
        'http://cdn.example.com/wp.jpg',
        'https://localhost/wp.png',
        'https://127.0.0.1/wp.png',
        'https://169.254.169.254/latest/meta-data/',
        'https://192.168.1.1/admin',
        'https://10.0.0.5/internal.png',
        'https://172.16.0.2/internal.png',
        'https://[::1]/wp.png',
      ]) {
        expect(
          () => WallpaperFetcher.validateSafeWallpaperUri(Uri.parse(unsafe)),
          throwsFormatException,
          reason: 'Should reject unsafe wallpaper URI: $unsafe',
        );
      }

      // Valid PNG, JPEG, WebP magic headers.
      expect(
        WallpaperFetcher.hasValidImageMagic(
          Uint8List.fromList(<int>[
            0x89,
            0x50,
            0x4E,
            0x47,
            0x0D,
            0x0A,
            0x1A,
            0x0A,
            0,
            0,
            0,
            0,
          ]),
        ),
        isTrue,
      );
      expect(
        WallpaperFetcher.hasValidImageMagic(
          Uint8List.fromList(<int>[
            0xFF,
            0xD8,
            0xFF,
            0xE0,
            0,
            16,
            0x4A,
            0x46,
            0x49,
            0x46,
            0,
            1,
          ]),
        ),
        isTrue,
      );
      expect(
        WallpaperFetcher.hasValidImageMagic(
          Uint8List.fromList(<int>[
            0x52,
            0x49,
            0x46,
            0x46,
            0,
            0,
            0,
            0,
            0x57,
            0x45,
            0x42,
            0x50,
          ]),
        ),
        isTrue,
      );
      // Reject HTML / arbitrary text payloads.
      expect(
        WallpaperFetcher.hasValidImageMagic(
          Uint8List.fromList(
            '<html><body>not an image</body></html>'.codeUnits,
          ),
        ),
        isFalse,
      );
    },
  );
}
