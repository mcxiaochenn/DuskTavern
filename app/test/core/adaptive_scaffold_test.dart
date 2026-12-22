import 'dart:async';

import 'package:dusk_tavern/app.dart';
import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/router/adaptive_scaffold.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/features/settings/settings_screen.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

class _MockCoreStatusNotifier extends CoreStatusNotifier {
  @override
  Future<CoreStatus> build() async {
    return const CoreStatus(
      initialized: true,
      coreVersion: '0.1.0',
      deviceId: 'diag-device-01',
      activeJobs: 1,
    );
  }

  @override
  Future<CoreStatus> refreshStatus() async {
    const refreshed = CoreStatus(
      initialized: true,
      coreVersion: '0.1.0',
      deviceId: 'diag-device-01',
      activeJobs: 2,
    );
    state = const AsyncData(refreshed);
    return refreshed;
  }
}

class _CountingCoreStatusNotifier extends CoreStatusNotifier {
  _CountingCoreStatusNotifier(this.onBuild);

  final VoidCallback onBuild;

  @override
  Future<CoreStatus> build() async {
    onBuild();
    return const CoreStatus(
      initialized: true,
      coreVersion: '0.1.0',
      deviceId: 'boot-device',
      activeJobs: 0,
    );
  }
}

void main() {
  Future<void> pumpApp(
    WidgetTester tester, {
    required Size size,
    EdgeInsets viewInsets = EdgeInsets.zero,
    SharedPreferences? prefs,
    HeartbeatStreamFactory? streamFactory,
    CancelJobCallback? cancelCallback,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1.0;
    tester.view.viewInsets = FakeViewPadding(
      left: viewInsets.left,
      top: viewInsets.top,
      right: viewInsets.right,
      bottom: viewInsets.bottom,
    );
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          if (prefs != null) sharedPreferencesProvider.overrideWithValue(prefs),
          coreStatusProvider.overrideWith(_MockCoreStatusNotifier.new),
          if (streamFactory != null)
            heartbeatStreamFactoryProvider.overrideWithValue(streamFactory),
          if (cancelCallback != null)
            cancelJobCallbackProvider.overrideWithValue(cancelCallback),
        ],
        child: const DuskTavernApp(),
      ),
    );
    await tester.pumpAndSettle();
  }

  group('AppearanceNotifier', () {
    test('defaults to dark theme and full glass quality', () {
      final container = ProviderContainer();
      addTearDown(container.dispose);

      final state = container.read(appearanceProvider);
      expect(state.themeMode, ThemeMode.dark);
      expect(state.glassQuality, GlassQuality.full);
    });

    test('hydrates and persists settings via SharedPreferences', () async {
      SharedPreferences.setMockInitialValues(<String, Object>{
        kAppearanceThemeModeKey: ThemeMode.light.name,
        kAppearanceGlassQualityKey: GlassQuality.balanced.name,
      });
      final prefs = await SharedPreferences.getInstance();

      final container = ProviderContainer(
        overrides: [sharedPreferencesProvider.overrideWithValue(prefs)],
      );
      addTearDown(container.dispose);

      expect(container.read(appearanceProvider).themeMode, ThemeMode.light);
      expect(
        container.read(appearanceProvider).glassQuality,
        GlassQuality.balanced,
      );

      final notifier = container.read(appearanceProvider.notifier);
      await notifier.setThemeMode(ThemeMode.system);
      await notifier.setGlassQuality(GlassQuality.lowOverhead);

      final reloaded = ProviderContainer(
        overrides: [sharedPreferencesProvider.overrideWithValue(prefs)],
      );
      addTearDown(reloaded.dispose);

      expect(reloaded.read(appearanceProvider).themeMode, ThemeMode.system);
      expect(
        reloaded.read(appearanceProvider).glassQuality,
        GlassQuality.lowOverhead,
      );
    });

    test('falls back to defaults on invalid persisted values', () async {
      SharedPreferences.setMockInitialValues(<String, Object>{
        kAppearanceThemeModeKey: 'unknown_theme',
        kAppearanceGlassQualityKey: 'unknown_quality',
      });
      final prefs = await SharedPreferences.getInstance();

      final container = ProviderContainer(
        overrides: [sharedPreferencesProvider.overrideWithValue(prefs)],
      );
      addTearDown(container.dispose);

      final state = container.read(appearanceProvider);
      expect(state.themeMode, ThemeMode.dark);
      expect(state.glassQuality, GlassQuality.full);
    });
  });

  group('AdaptiveScaffold', () {
    testWidgets('renders floating pill bottom nav on mobile', (tester) async {
      await pumpApp(tester, size: const Size(390, 844));

      expect(find.byKey(const Key('mobile_bottom_nav')), findsOneWidget);
      expect(find.byType(NavigationRail), findsNothing);
      final filters = tester.widgetList<BackdropFilter>(
        find.byType(BackdropFilter),
      );
      expect(filters.length, inInclusiveRange(1, 3));
    });

    testWidgets('hides mobile bottom nav when keyboard is visible', (
      tester,
    ) async {
      await pumpApp(
        tester,
        size: const Size(390, 844),
        viewInsets: const EdgeInsets.only(bottom: 300),
      );

      expect(find.byKey(const Key('mobile_bottom_nav')), findsNothing);
      expect(find.byType(BackdropFilter), findsNothing);
    });

    testWidgets('renders collapsible 76dp NavigationRail on tablet', (
      tester,
    ) async {
      await pumpApp(tester, size: const Size(768, 1024));

      expect(find.byKey(const Key('mobile_bottom_nav')), findsNothing);
      final railFinder = find.byKey(const Key('tablet_nav_rail'));
      expect(railFinder, findsOneWidget);
      final rail = tester.widget<NavigationRail>(railFinder);
      expect(rail.minWidth, DuskBreakpoints.tabletRailWidth);
      expect(rail.extended, isFalse);

      await tester.tap(find.byKey(const Key('tablet_rail_toggle')));
      await tester.pumpAndSettle();

      final expanded = tester.widget<NavigationRail>(railFinder);
      expect(expanded.extended, isTrue);
    });

    testWidgets('renders fixed 72dp NavigationRail on desktop', (tester) async {
      await pumpApp(tester, size: const Size(1280, 800));

      expect(find.byKey(const Key('mobile_bottom_nav')), findsNothing);
      final railFinder = find.byKey(const Key('desktop_nav_rail'));
      expect(railFinder, findsOneWidget);
      final rail = tester.widget<NavigationRail>(railFinder);
      expect(rail.minWidth, DuskBreakpoints.desktopRailWidth);
      expect(find.byKey(const Key('tablet_rail_toggle')), findsNothing);
    });

    testWidgets('switches all 4 top-level routes via go_router', (
      tester,
    ) async {
      await pumpApp(tester, size: const Size(390, 844));

      expect(find.text('角色库'), findsOneWidget);

      await tester.tap(find.byKey(const Key('nav_dest_chat')));
      await tester.pumpAndSettle();
      expect(
        find.text('流式对话与分支树舞台将在后续版本开放。消息列表严格保持零毛玻璃开销以保障高刷流畅度。'),
        findsOneWidget,
      );

      await tester.tap(find.byKey(const Key('nav_dest_world_info')));
      await tester.pumpAndSettle();
      expect(find.text('世界书条目编辑与递归关键词匹配引擎将在后续版本接入。'), findsOneWidget);

      await tester.tap(find.byKey(const Key('nav_dest_settings')));
      await tester.pumpAndSettle();
      expect(find.text('设置与核心诊断'), findsOneWidget);
    });

    testWidgets('initializes coreStatusProvider on startup without settings', (
      tester,
    ) async {
      var buildCount = 0;
      tester.view.physicalSize = const Size(390, 844);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            coreStatusProvider.overrideWith(
              () => _CountingCoreStatusNotifier(() => buildCount++),
            ),
          ],
          child: const DuskTavernApp(),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('角色库'), findsOneWidget);
      expect(buildCount, 1);
    });

    testWidgets('placeholder scroll views include mobile nav clearance', (
      tester,
    ) async {
      await pumpApp(tester, size: const Size(390, 420));

      for (final navKey in <String>[
        'nav_dest_gallery',
        'nav_dest_chat',
        'nav_dest_world_info',
      ]) {
        await tester.tap(find.byKey(Key(navKey)));
        await tester.pumpAndSettle();
        final scrollView = tester.widget<SingleChildScrollView>(
          find.byType(SingleChildScrollView).last,
        );
        final resolved = scrollView.padding!.resolve(TextDirection.ltr);
        expect(
          resolved.bottom,
          greaterThanOrEqualTo(DuskBreakpoints.mobileNavClearance),
        );
      }
    });

    testWidgets('nav item and option pill avoid duplicated semantic labels', (
      tester,
    ) async {
      final handle = tester.ensureSemantics();
      try {
        await pumpApp(tester, size: const Size(390, 844));
        final navNode = tester.getSemantics(
          find.byKey(const Key('nav_dest_gallery')),
        );
        expect(navNode.label, '角色');

        await tester.tap(find.byKey(const Key('nav_dest_settings')));
        await tester.pumpAndSettle();
        final pillNode = tester.getSemantics(
          find.byKey(const Key('theme_mode_dark')),
        );
        expect(pillNode.label, '深色');
      } finally {
        handle.dispose();
      }
    });
  });

  group('SettingsScreen', () {
    testWidgets('switches theme and disables BackdropFilter in lowOverhead', (
      tester,
    ) async {
      SharedPreferences.setMockInitialValues(<String, Object>{});
      final prefs = await SharedPreferences.getInstance();
      await pumpApp(tester, size: const Size(390, 844), prefs: prefs);

      await tester.tap(find.byKey(const Key('nav_dest_settings')));
      await tester.pumpAndSettle();

      expect(find.byType(BackdropFilter), findsOneWidget);
      expect(
        tester.widget<MaterialApp>(find.byType(MaterialApp)).themeMode,
        ThemeMode.dark,
      );

      await tester.tap(find.byKey(const Key('theme_mode_light')));
      await tester.pumpAndSettle();
      expect(
        tester.widget<MaterialApp>(find.byType(MaterialApp)).themeMode,
        ThemeMode.light,
      );

      await tester.tap(find.byKey(const Key('glass_quality_low_overhead')));
      await tester.pumpAndSettle();
      expect(find.byType(BackdropFilter), findsNothing);
    });

    testWidgets('displays core status and streams heartbeat diagnostics', (
      tester,
    ) async {
      final controller = StreamController<CoreHeartbeat>.broadcast();
      addTearDown(controller.close);
      String? cancelledJobId;

      await pumpApp(
        tester,
        size: const Size(1280, 800),
        streamFactory: ({required int intervalMs, int maxTicks = 0}) {
          expect(intervalMs, 1000);
          expect(maxTicks, 0);
          return controller.stream;
        },
        cancelCallback: (jobId) async {
          cancelledJobId = jobId;
          return true;
        },
      );

      await tester.tap(find.byKey(const Key('nav_dest_settings')));
      await tester.pumpAndSettle();

      expect(find.text('v0.1.0'), findsOneWidget);
      expect(find.text('diag-device-01'), findsOneWidget);
      expect(find.text('1'), findsOneWidget);

      await tester.tap(find.byKey(const Key('refresh_core_status')));
      await tester.pumpAndSettle();
      expect(find.text('2'), findsOneWidget);

      final listScrollable =
          find
              .descendant(
                of: find.byType(ListView),
                matching: find.byType(Scrollable),
              )
              .first;
      await tester.scrollUntilVisible(
        find.byKey(const Key('heartbeat_toggle')),
        200,
        scrollable: listScrollable,
      );
      await tester.ensureVisible(find.byKey(const Key('heartbeat_toggle')));
      await tester.pumpAndSettle();

      await tester.tap(find.byKey(const Key('heartbeat_toggle')));
      await tester.pump();
      controller.add(
        CoreHeartbeat(jobId: 'job-42', seq: BigInt.from(7), timestampMs: 12345),
      );
      await tester.pump();

      expect(find.text('job-42'), findsOneWidget);
      expect(find.text('7'), findsOneWidget);
      expect(find.text('12345'), findsOneWidget);

      await tester.tap(find.byKey(const Key('heartbeat_toggle')));
      await tester.pumpAndSettle();
      expect(find.text('已停止'), findsOneWidget);
      expect(cancelledJobId, 'job-42');
    });
  });
}
