import 'dart:async';

import 'package:dusk_tavern/app.dart';
import 'package:dusk_tavern/core/platform/device_info_service.dart';
import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/providers/world_info_provider.dart';
import 'package:dusk_tavern/core/router/adaptive_scaffold.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_nav_tile.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/features/settings/settings_screen.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

class _StubPresetRepo implements PresetRepository {
  @override
  Future<List<PresetDto>> listPresets() async => const <PresetDto>[];

  @override
  Future<PresetDto> upsertPreset(PresetDto dto) => throw UnimplementedError();

  @override
  Future<void> deletePreset(String id) async {}

  @override
  Future<ImportPresetResultDto> importExternalPresetJson({
    required String jsonStr,
    String? fallbackName,
  }) => throw UnimplementedError();

  @override
  Future<String> exportExternalPresetJson({required String presetId}) =>
      throw UnimplementedError();
}

class _MockCoreStatusNotifier extends CoreStatusNotifier {
  @override
  Future<CoreStatus> build() async {
    return const CoreStatus(
      initialized: true,
      coreVersion: '0.1.1',
      deviceId: 'diag-device-01',
      activeJobs: 1,
    );
  }

  @override
  Future<CoreStatus> refreshStatus() async {
    const refreshed = CoreStatus(
      initialized: true,
      coreVersion: '0.1.1',
      deviceId: 'diag-device-01',
      activeJobs: 2,
    );
    state = const AsyncData(refreshed);
    return refreshed;
  }
}

class _StubAuditLogRepo implements AuditLogRepository {
  @override
  Future<AuditLogPolicyDto> getPolicy() async => const AuditLogPolicyDto(
    enabled: false,
    retentionDays: 30,
    maxEntries: 1000,
  );

  @override
  Future<AuditLogPolicyDto> updatePolicy(AuditLogPolicyDto policy) async =>
      policy;

  @override
  Future<AuditLogPageDto> listLogs({
    String? category,
    int limit = 100,
    int offset = 0,
  }) async =>
      const AuditLogPageDto(entries: <AuditLogEntryDto>[], totalCount: 0);

  @override
  Future<bool> appendClientLog(ClientAuditLogInputDto entry) async => false;

  @override
  Future<AuditLogPruneResultDto> pruneLogs() async =>
      const AuditLogPruneResultDto(removedCount: 0, remainingCount: 0);

  @override
  Future<int> clearLogs() async => 0;

  @override
  Future<String> exportJsonl() async => '';
}

class _StubProbeGateway implements ProviderProbeGateway {
  @override
  Future<ListModelsResultDto> listModels(ProviderProbeRequestDto req) async =>
      const ListModelsResultDto(models: <ProviderModelDto>[], latencyMs: 12);

  @override
  Future<ProviderVerifyResultDto> verifyConnection(
    ProviderProbeRequestDto req,
  ) async => const ProviderVerifyResultDto(
    ok: true,
    latencyMs: 12,
    checkMode: ProviderVerifyModeDto.chatCompletion,
    message: 'OK',
  );

  @override
  Future<HitokotoQuoteDto> fetchHitokoto() async =>
      const HitokotoQuoteDto(text: '暮色渐浓，故事正好');
}

class _StubPlatformBridge implements PlatformBridge {
  @override
  Future<DeviceEnvironmentInfo> getDeviceInfo() async =>
      const DeviceEnvironmentInfo(
        deviceModel: 'Test Device',
        osName: 'Android 版本',
        osVersion: '16',
        osBuild: 'TestBuild',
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
  Future<NetworkTransportType> getNetworkTransport() async =>
      NetworkTransportType.wifi;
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

class _StubGalleryRepo implements GalleryRepository {
  @override
  Future<List<CharacterSummaryDto>> listCharacters({
    String? query,
    String? tag,
  }) async => const <CharacterSummaryDto>[
    CharacterSummaryDto(
      id: 'char-stub-1',
      name: 'Aria',
      tags: <String>['fantasy'],
      updatedHlc: '1000-0000-dev',
    ),
  ];

  @override
  Future<CharacterDetailDto> getCharacter(String id) =>
      throw UnimplementedError();

  @override
  Future<CharacterDetailDto> upsertCharacter(CharacterDetailDto dto) =>
      throw UnimplementedError();

  @override
  Future<ImportCharacterResultDto> importCharacterBytes({
    required String filename,
    required Uint8List bytes,
  }) => throw UnimplementedError();

  @override
  Future<ExportPngResultDto> exportCharacterPng({
    required String id,
    required bool writeV2Backfill,
  }) => throw UnimplementedError();

  @override
  Future<ExportCharxResultDto> exportCharacterCharx({required String id}) =>
      throw UnimplementedError();

  @override
  Future<void> deleteCharacter(String id) async {}

  @override
  Future<Uint8List> getBlobBytes(String relPath) async => Uint8List(0);

  @override
  Future<String> putBlobBytes({
    required Uint8List bytes,
    required String ext,
  }) async => 'blobs/ab/stub.$ext';

  @override
  Future<ChatMetaDto> createChat({
    required String characterId,
    String? personaId,
    String? presetId,
  }) => throw UnimplementedError();
}

class _StubWorldInfoRepo implements WorldInfoRepository {
  @override
  Future<List<WorldInfoSummaryDto>> listWorldInfos() async =>
      const <WorldInfoSummaryDto>[];

  @override
  Future<WorldInfoDto> getWorldInfo(String id) => throw UnimplementedError();

  @override
  Future<WorldInfoDto> upsertWorldInfo(WorldInfoDto dto) =>
      throw UnimplementedError();

  @override
  Future<void> deleteWorldInfo(String id) async {}
}

class _StubSettingsRepo implements SettingsRepository {
  @override
  Future<List<PersonaDto>> listPersonas() async => const <PersonaDto>[];

  @override
  Future<PersonaDto> upsertPersona(PersonaDto dto) =>
      throw UnimplementedError();

  @override
  Future<void> deletePersona(String id) async {}

  @override
  Future<RebuildStatsDto> rebuildLocalIndex() async => const RebuildStatsDto(
    characters: 1,
    personas: 0,
    worldInfos: 0,
    presets: 0,
    chats: 0,
    groupChats: 0,
    messagesIndexed: 0,
    conflicts: 0,
    rebuiltAt: '2026-12-23T00:00:00.000Z',
  );
}

class _StubChatRepo implements ChatRepository {
  @override
  Future<List<ChatSummaryDto>> listChats({String? characterId}) async =>
      const <ChatSummaryDto>[];

  @override
  Future<ChatMetaDto> createChat({
    required String characterId,
    String? personaId,
    String? presetId,
  }) => throw UnimplementedError();

  @override
  Future<void> deleteChat(String chatId) async {}

  @override
  Future<ReasoningOverrideDto?> getChatGenerationOverride(
    String chatId,
  ) async => null;

  @override
  Future<void> setChatGenerationOverride(
    String chatId,
    ReasoningOverrideDto? overrideDto,
  ) async {}

  @override
  Future<ChatTreeDto> getChatTree(String chatId) => throw UnimplementedError();

  @override
  Stream<ChatStreamEventDto> streamSendMessage(SendMessageRequestDto req) =>
      const Stream<ChatStreamEventDto>.empty();

  @override
  Stream<ChatStreamEventDto> streamRegenerateSwipe(RegenerateRequestDto req) =>
      const Stream<ChatStreamEventDto>.empty();

  @override
  Future<ChatMessageDto> editMessageContent({
    required String chatId,
    required String msgId,
    required int swipeIndex,
    required String newContent,
  }) => throw UnimplementedError();

  @override
  Future<void> deleteMessageSoft({
    required String chatId,
    required String msgId,
  }) async {}

  @override
  Future<void> setActiveBranch({
    required String chatId,
    required String leafMsgId,
  }) async {}

  @override
  Future<void> setActiveSwipe({
    required String chatId,
    required String msgId,
    required int swipeIndex,
  }) async {}

  @override
  Future<ChatMetaDto> updateAuthorNote({
    required String chatId,
    required AuthorNoteDto note,
  }) => throw UnimplementedError();

  @override
  Future<bool> cancelJob(String jobId) async => true;

  @override
  Future<ChatMessageDto> setMessageHidden({
    required String chatId,
    required String msgId,
    required bool hidden,
    bool isGroup = false,
  }) => throw UnimplementedError();

  @override
  Stream<ChatStreamEventDto> streamContinueMessage(
    ContinueMessageRequestDto req,
  ) => const Stream<ChatStreamEventDto>.empty();

  @override
  Stream<ChatStreamEventDto> streamImpersonate(ImpersonateRequestDto req) =>
      const Stream<ChatStreamEventDto>.empty();

  @override
  Future<ChatStorySummaryDto> updateChatSummary({
    required String chatId,
    required bool isGroup,
    required ChatStorySummaryDto summary,
  }) async => summary;

  @override
  Stream<ChatStreamEventDto> streamSummarizeChat(SummarizeChatRequestDto req) =>
      const Stream<ChatStreamEventDto>.empty();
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
          galleryRepositoryProvider.overrideWithValue(_StubGalleryRepo()),
          chatRepositoryProvider.overrideWithValue(_StubChatRepo()),
          worldInfoRepositoryProvider.overrideWithValue(_StubWorldInfoRepo()),
          settingsRepositoryProvider.overrideWithValue(_StubSettingsRepo()),
          auditLogRepositoryProvider.overrideWithValue(_StubAuditLogRepo()),
          providerProbeGatewayProvider.overrideWithValue(_StubProbeGateway()),
          platformBridgeProvider.overrideWithValue(_StubPlatformBridge()),
          presetRepositoryProvider.overrideWithValue(_StubPresetRepo()),
          secretStorageBackendProvider.overrideWithValue(
            InMemorySecretBackend(),
          ),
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
      expect(find.text('继续你与角色的故事'), findsOneWidget);

      await tester.tap(find.byKey(const Key('nav_dest_world_info')));
      await tester.pumpAndSettle();
      expect(find.text('存放世界观与背景设定，聊天提到关键词时自动生效。'), findsOneWidget);

      await tester.tap(find.byKey(const Key('nav_dest_settings')));
      await tester.pumpAndSettle();
      expect(find.text('管理对话偏好、外观效果、数据备份与应用更新。'), findsOneWidget);
      expect(find.byKey(const Key('settings_nav_developer')), findsNothing);
      expect(find.byKey(const Key('refresh_core_status')), findsNothing);
      expect(find.byKey(const Key('heartbeat_toggle')), findsNothing);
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
            galleryRepositoryProvider.overrideWithValue(_StubGalleryRepo()),
            chatRepositoryProvider.overrideWithValue(_StubChatRepo()),
            worldInfoRepositoryProvider.overrideWithValue(_StubWorldInfoRepo()),
            settingsRepositoryProvider.overrideWithValue(_StubSettingsRepo()),
            auditLogRepositoryProvider.overrideWithValue(_StubAuditLogRepo()),
            secretStorageBackendProvider.overrideWithValue(
              InMemorySecretBackend(),
            ),
          ],
          child: const DuskTavernApp(),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('角色库'), findsOneWidget);
      expect(buildCount, 1);
    });

    testWidgets('top-level scroll views include mobile nav clearance', (
      tester,
    ) async {
      await pumpApp(tester, size: const Size(390, 420));

      // Gallery uses CustomScrollView whose last SliverPadding holds bottom clearance.
      final galleryPadding = tester.widget<SliverPadding>(
        find.byType(SliverPadding).last,
      );
      expect(
        galleryPadding.padding.resolve(TextDirection.ltr).bottom,
        greaterThanOrEqualTo(DuskBreakpoints.mobileNavClearance),
      );

      // Chat list uses ListView with explicit bottom padding.
      await tester.tap(find.byKey(const Key('nav_dest_chat')));
      await tester.pumpAndSettle();
      final chatList = tester.widget<ListView>(find.byType(ListView).last);
      expect(
        chatList.padding!.resolve(TextDirection.ltr).bottom,
        greaterThanOrEqualTo(DuskBreakpoints.mobileNavClearance),
      );

      // World Info uses ListView with explicit bottom padding.
      await tester.tap(find.byKey(const Key('nav_dest_world_info')));
      await tester.pumpAndSettle();
      final wiList = tester.widget<ListView>(find.byType(ListView).last);
      expect(
        wiList.padding!.resolve(TextDirection.ltr).bottom,
        greaterThanOrEqualTo(DuskBreakpoints.mobileNavClearance),
      );
    });

    testWidgets(
      'hideMobileBottomNav avoids adding phantom bottom nav clearance',
      (tester) async {
        tester.view.physicalSize = const Size(390, 844);
        tester.view.devicePixelRatio = 1.0;
        addTearDown(tester.view.reset);

        double? observedBottomPadding;
        final router = GoRouter(
          initialLocation: '/chat',
          routes: <RouteBase>[
            StatefulShellRoute.indexedStack(
              builder: (context, state, navigationShell) {
                return AdaptiveScaffold(
                  navigationShell: navigationShell,
                  currentUriPath: state.uri.path,
                  hideMobileBottomNav: true,
                );
              },
              branches: <StatefulShellBranch>[
                StatefulShellBranch(
                  routes: <RouteBase>[
                    GoRoute(
                      path: '/chat',
                      builder: (context, state) {
                        observedBottomPadding =
                            MediaQuery.paddingOf(context).bottom;
                        return const SizedBox.expand();
                      },
                    ),
                  ],
                ),
              ],
            ),
          ],
        );
        addTearDown(router.dispose);

        await tester.pumpWidget(
          ProviderScope(child: MaterialApp.router(routerConfig: router)),
        );
        await tester.pumpAndSettle();

        expect(find.byKey(const Key('mobile_bottom_nav')), findsNothing);
        expect(observedBottomPadding, equals(0.0));
      },
    );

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
        await tester.tap(find.byKey(const Key('settings_nav_appearance')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('appearance_nav_theme')));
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
      await tester.tap(find.byKey(const Key('settings_nav_appearance')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('appearance_nav_theme')));
      await tester.pumpAndSettle();

      expect(find.byType(BackdropFilter), findsOneWidget);
      expect(
        tester.widget<MaterialApp>(find.byType(MaterialApp)).themeMode,
        ThemeMode.dark,
      );
      final darkOverlay =
          tester
              .widget<AnnotatedRegion<SystemUiOverlayStyle>>(
                find.byType(AnnotatedRegion<SystemUiOverlayStyle>).first,
              )
              .value;
      expect(darkOverlay.statusBarIconBrightness, Brightness.light);

      await tester.ensureVisible(find.byKey(const Key('theme_mode_light')));
      await tester.tap(find.byKey(const Key('theme_mode_light')));
      await tester.pumpAndSettle();
      expect(
        tester.widget<MaterialApp>(find.byType(MaterialApp)).themeMode,
        ThemeMode.light,
      );
      final lightOverlay =
          tester
              .widget<AnnotatedRegion<SystemUiOverlayStyle>>(
                find.byType(AnnotatedRegion<SystemUiOverlayStyle>).first,
              )
              .value;
      expect(lightOverlay.statusBarIconBrightness, Brightness.dark);

      await tester.tap(find.byIcon(Icons.arrow_back_rounded).first);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('appearance_nav_glass')));
      await tester.pumpAndSettle();

      await tester.ensureVisible(
        find.byKey(const Key('glass_quality_low_overhead')),
      );
      await tester.tap(find.byKey(const Key('glass_quality_low_overhead')));
      await tester.pumpAndSettle();
      expect(find.byType(BackdropFilter), findsNothing);
    });

    testWidgets(
      'unlocks developer options from About and streams heartbeat diagnostics',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final controller = StreamController<CoreHeartbeat>.broadcast();
        addTearDown(controller.close);
        String? cancelledJobId;

        await pumpApp(
          tester,
          size: const Size(1280, 800),
          prefs: prefs,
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

        // Main Settings screen hides developer diagnostics by default.
        expect(find.byKey(const Key('refresh_core_status')), findsNothing);
        expect(find.byKey(const Key('heartbeat_toggle')), findsNothing);
        expect(find.byKey(const Key('settings_nav_developer')), findsNothing);

        // Open About and tap version 7 times to unlock Developer Options.
        final settingsScroll =
            find
                .descendant(
                  of: find.byType(ListView),
                  matching: find.byType(Scrollable),
                )
                .first;
        await tester.scrollUntilVisible(
          find.byKey(const Key('settings_nav_about')),
          200,
          scrollable: settingsScroll,
        );
        await tester.ensureVisible(find.byKey(const Key('settings_nav_about')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('settings_nav_about')));
        await tester.pumpAndSettle();

        for (var i = 0; i < 7; i++) {
          await tester.tap(find.byKey(const Key('about_version_tap')));
          await tester.pump();
        }
        await tester.pump(const Duration(seconds: 5));
        await tester.pumpAndSettle();

        await tester.tap(find.byKey(const Key('about_back_button')));
        await tester.pumpAndSettle();

        final settingsScrollAfter =
            find
                .descendant(
                  of: find.byType(ListView),
                  matching: find.byType(Scrollable),
                )
                .first;
        await tester.scrollUntilVisible(
          find.byKey(const Key('settings_nav_developer')),
          200,
          scrollable: settingsScrollAfter,
        );
        await tester.ensureVisible(
          find.byKey(const Key('settings_nav_developer')),
        );
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('settings_nav_developer')));
        await tester.pumpAndSettle();

        final listScrollable =
            find
                .descendant(
                  of: find.byType(ListView),
                  matching: find.byType(Scrollable),
                )
                .first;
        await tester.scrollUntilVisible(
          find.byKey(const Key('refresh_core_status')),
          200,
          scrollable: listScrollable,
        );
        await tester.pumpAndSettle();

        expect(find.text('v0.1.1'), findsOneWidget);
        expect(find.text('diag-device-01'), findsOneWidget);
        expect(find.text('1'), findsOneWidget);

        await tester.tap(find.byKey(const Key('refresh_core_status')));
        await tester.pumpAndSettle();
        expect(find.text('2'), findsOneWidget);

        await tester.scrollUntilVisible(
          find.byKey(const Key('heartbeat_toggle')),
          200,
          scrollable: listScrollable,
        );
        await tester.ensureVisible(find.byKey(const Key('heartbeat_toggle')));
        await tester.pumpAndSettle();
        // Verify button rect & label for diagnostics
        await tester.tap(find.byKey(const Key('heartbeat_toggle')));
        await tester.pump();
        controller.add(
          CoreHeartbeat(
            jobId: 'job-42',
            seq: BigInt.from(7),
            timestampMs: 12345,
          ),
        );
        await tester.pumpAndSettle();

        expect(find.text('job-42'), findsOneWidget);
        expect(find.text('7'), findsOneWidget);
        expect(find.text('12345'), findsOneWidget);

        await tester.tap(find.byKey(const Key('heartbeat_toggle')));
        await tester.pumpAndSettle();
        expect(find.text('已停止'), findsOneWidget);
        expect(cancelledJobId, 'job-42');
      },
    );

    testWidgets(
      'mobile sub-pages hide floating bottom nav and Settings avoids nested card-in-card tiles',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();

        await pumpApp(tester, size: const Size(390, 844), prefs: prefs);

        // Top-level Gallery shows floating mobile bottom nav.
        expect(find.byKey(const Key('mobile_bottom_nav')), findsOneWidget);

        // Switch to Settings root: bottom nav visible, DuskNavTile has no inner SquircleCard.
        await tester.tap(find.byKey(const Key('nav_dest_settings')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('mobile_bottom_nav')), findsOneWidget);
        expect(
          find.descendant(
            of: find.byType(DuskNavTile),
            matching: find.byType(SquircleCard),
          ),
          findsNothing,
        );

        // Entering Appearance sub-page hides mobile bottom nav.
        await tester.tap(find.byKey(const Key('settings_nav_appearance')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('mobile_bottom_nav')), findsNothing);

        // Returning to Settings root restores mobile bottom nav.
        await tester.tap(find.byKey(const Key('appearance_back_button')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('mobile_bottom_nav')), findsOneWidget);

        // Entering About sub-page hides mobile bottom nav.
        final settingsScroll =
            find
                .descendant(
                  of: find.byType(ListView),
                  matching: find.byType(Scrollable),
                )
                .first;
        await tester.scrollUntilVisible(
          find.byKey(const Key('settings_nav_about')),
          200,
          scrollable: settingsScroll,
        );
        // Drag slightly further so the bottom-most tile clears the floating bottom nav bar.
        await tester.drag(settingsScroll, const Offset(0, -180));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('settings_nav_about')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('mobile_bottom_nav')), findsNothing);

        await tester.tap(find.byKey(const Key('about_back_button')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('mobile_bottom_nav')), findsOneWidget);
      },
    );
  });
}
