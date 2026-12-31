import 'package:dusk_tavern/core/platform/device_info_service.dart';
import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/core/providers/backup_storage_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/update_provider.dart';
import 'package:dusk_tavern/core/providers/usage_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_palette.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/features/chat/widgets/message_bubble.dart';
import 'package:dusk_tavern/features/settings/appearance/glass_settings_screen.dart';
import 'package:dusk_tavern/features/settings/backup/backup_screen.dart';
import 'package:dusk_tavern/features/settings/developer_options_screen.dart';
import 'package:dusk_tavern/features/settings/storage/storage_screen.dart';
import 'package:dusk_tavern/features/settings/update/update_screen.dart';
import 'package:dusk_tavern/features/settings/usage/usage_screen.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

class _FakeUsageRepo implements UsageRepository {
  @override
  Future<UsageSummaryReportDto> querySummary({
    String? startTs,
    String? endTs,
    required UsageGroupByDto groupBy,
  }) async {
    return UsageSummaryReportDto(
      totals: UsageTotalsDto(
        requestCount: BigInt.from(3),
        promptTokens: BigInt.from(1200),
        completionTokens: BigInt.from(450),
        cachedPromptTokens: BigInt.from(300),
        reasoningTokens: BigInt.from(120),
        estimatedCount: BigInt.zero,
        costs: const <CurrencyCostDto>[
          CurrencyCostDto(currency: 'USD', amount: 0.0123),
        ],
      ),
      buckets: <UsageBucketDto>[
        UsageBucketDto(
          key: 'deepseek-flash',
          label: 'deepseek-flash',
          totals: UsageTotalsDto(
            requestCount: BigInt.from(3),
            promptTokens: BigInt.from(1200),
            completionTokens: BigInt.from(450),
            cachedPromptTokens: BigInt.from(300),
            reasoningTokens: BigInt.from(120),
            estimatedCount: BigInt.zero,
            costs: const <CurrencyCostDto>[
              CurrencyCostDto(currency: 'USD', amount: 0.0123),
            ],
          ),
        ),
      ],
      budget: const UsageBudgetStatusDto(
        enabled: true,
        currency: 'USD',
        monthlyLimit: 10.0,
        spent: 0.0123,
        ratio: 0.00123,
        alertLevel: 'none',
      ),
    );
  }

  @override
  Future<ChatUsageReportDto> getChatUsage(
    String chatId, {
    int limit = 30,
  }) async => throw UnimplementedError();

  @override
  Future<String> exportCsv({String? startTs, String? endTs}) async =>
      'ts,model_id\n';

  @override
  Future<int> clearUsage({String? beforeTs}) async => 0;

  @override
  Future<List<ModelCatalogEntryDto>> listModelCatalog() async =>
      const <ModelCatalogEntryDto>[];

  @override
  Future<ModelCatalogEntryDto?> matchModelProfile(
    String modelId,
    String baseUrl,
  ) async => null;

  @override
  Future<ModelCatalogEntryDto> upsertPricingRule(
    ModelCatalogEntryDto dto,
  ) async => dto;

  @override
  Future<bool> deletePricingRule(String id) async => true;

  @override
  Future<void> setBuiltinRuleEnabled(String id, bool enabled) async {}

  @override
  Future<void> validateRegex(String pattern) async {}

  @override
  Future<UsageBudgetConfigDto> getBudget() async => const UsageBudgetConfigDto(
    enabled: false,
    currency: 'USD',
    monthlyLimit: 0,
  );

  @override
  Future<UsageBudgetStatusDto> setBudget(UsageBudgetConfigDto config) async =>
      UsageBudgetStatusDto(
        enabled: config.enabled,
        currency: config.currency,
        monthlyLimit: config.monthlyLimit,
        spent: 0,
        ratio: 0,
        alertLevel: 'none',
      );
}

class _FakeBackupStorageRepo implements BackupStorageRepository {
  @override
  Future<BackupCreateResultDto> createBackup(BackupOptionsDto opts) async =>
      throw UnimplementedError();

  @override
  Stream<BackupProgressDto> streamCreateBackup(BackupOptionsDto opts) =>
      const Stream<BackupProgressDto>.empty();

  @override
  Future<BackupManifestDto> inspectBackup(String path) async =>
      throw UnimplementedError();

  @override
  Future<RestoreReportDto> restoreBackup(
    String path,
    RestoreModeDto mode,
  ) async => throw UnimplementedError();

  @override
  Future<AutoBackupPolicyDto> getAutoBackupPolicy() async =>
      const AutoBackupPolicyDto(enabled: false, interval: 'weekly', keep: 5);

  @override
  Future<AutoBackupPolicyDto> setAutoBackupPolicy(
    AutoBackupPolicyDto policy,
  ) async => policy;

  @override
  Future<BackupCreateResultDto?> runAutoBackupIfDue() async => null;

  @override
  Future<List<LocalBackupItemDto>> listLocalBackups() async =>
      <LocalBackupItemDto>[
        LocalBackupItemDto(
          path: '/tmp/test.dtbak',
          name: 'DuskTavern-test.dtbak',
          sizeBytes: BigInt.from(2048),
          createdAt: '2026-12-28T00:00:00Z',
          isAuto: false,
        ),
      ];

  @override
  Future<int> deleteLocalBackups(List<String> paths) async => paths.length;

  @override
  Future<String> exportChat(String chatId, ChatExportFormatDto format) async =>
      '/tmp/chat.md';

  @override
  Future<StorageReportDto> getStorageReport() async => StorageReportDto(
    totalBytes: BigInt.from(4096),
    categories: <StorageCategoryItemDto>[
      StorageCategoryItemDto(
        key: 'chats',
        label: '对话记录',
        sizeBytes: BigInt.from(3072),
        fileCount: BigInt.from(4),
        clearable: false,
      ),
      StorageCategoryItemDto(
        key: 'thumbnails',
        label: '缩略图缓存',
        sizeBytes: BigInt.from(1024),
        fileCount: BigInt.from(2),
        clearable: true,
      ),
    ],
    largestChats: <LargestChatItemDto>[
      LargestChatItemDto(
        chatId: 'c-1',
        title: '测试长对话',
        characterId: 'char-1',
        sizeBytes: BigInt.from(2048),
      ),
    ],
    orphanBlobCount: BigInt.zero,
    orphanBlobBytes: BigInt.zero,
  );

  @override
  Future<int> clearStorageCache(CacheKindDto kind) async => 1024;

  @override
  Future<int> vacuumLocalIndex() async => 512;

  @override
  Future<GcReportDto> gcOrphanBlobs({required bool dryRun}) async =>
      GcReportDto(
        dryRun: dryRun,
        orphanCount: BigInt.zero,
        freedBytes: BigInt.zero,
      );
}

class _FakeGalleryRepo implements GalleryRepository {
  @override
  Future<List<CharacterSummaryDto>> listCharacters({
    String? query,
    String? tag,
  }) async => const <CharacterSummaryDto>[];

  @override
  Future<CharacterDetailDto> getCharacter(String id) async =>
      throw UnimplementedError();

  @override
  Future<CharacterDetailDto> upsertCharacter(CharacterDetailDto dto) async =>
      throw UnimplementedError();

  @override
  Future<ImportCharacterResultDto> importCharacterBytes({
    required String filename,
    required Uint8List bytes,
  }) async => throw UnimplementedError();

  @override
  Future<ExportPngResultDto> exportCharacterPng({
    required String id,
    required bool writeV2Backfill,
  }) async => throw UnimplementedError();

  @override
  Future<ExportCharxResultDto> exportCharacterCharx({
    required String id,
  }) async => throw UnimplementedError();

  @override
  Future<void> deleteCharacter(String id) async {}

  @override
  Future<Uint8List> getBlobBytes(String relPath) async =>
      throw UnimplementedError();

  @override
  Future<String> putBlobBytes({
    required Uint8List bytes,
    required String ext,
  }) async => throw UnimplementedError();

  @override
  Future<ChatMetaDto> createChat({
    required String characterId,
    String? personaId,
    String? presetId,
  }) async => throw UnimplementedError();
}

class _FakeUpdateRepo implements UpdateRepository {
  UpdateCheckRequestDto? lastRequest;

  @override
  Future<UpdateCheckResultDto> checkForUpdate(UpdateCheckRequestDto req) async {
    lastRequest = req;
    return UpdateCheckResultDto(
      hasUpdate: true,
      channel: req.channel,
      reason: 'newer_version',
      latest: UpdateManifestDto(
        schema: 1,
        channel: req.channel,
        version: '0.2.1',
        build: BigInt.from(100),
        gitSha: 'abc1234',
        tag: 'v0.2.1',
        publishedAt: '2026-12-28T00:00:00Z',
        notes: '### 更新日志\n- 新增体验优化',
        htmlUrl:
            'https://github.com/mcxiaochenn/DuskTavern/releases/tag/v0.2.1',
        assets: const <UpdateAssetDto>[],
      ),
    );
  }

  @override
  Stream<UpdateDownloadProgressDto> streamDownload(
    UpdateAssetDto asset, {
    String? allowedMirrorBase,
  }) => const Stream<UpdateDownloadProgressDto>.empty();
}

class _FakePlatformBridge implements PlatformBridge {
  @override
  Future<DeviceEnvironmentInfo> getDeviceInfo() async =>
      const DeviceEnvironmentInfo(
        deviceModel: 'Test',
        osName: 'OS',
        osVersion: '1',
        osBuild: '1',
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

class _ReadyCore extends CoreStatusNotifier {
  @override
  Future<CoreStatus> build() async => const CoreStatus(
    initialized: true,
    coreVersion: '0.2.0',
    deviceId: 'test',
    activeJobs: 0,
  );
}

void main() {
  test('DuskPalette.fromSeed keeps WCAG >= 4.5 for all 8 presets', () {
    for (final preset in kDuskSeedPresets) {
      for (final brightness in Brightness.values) {
        final c = DuskPalette.fromSeed(preset.color, brightness);
        final ratio = DuskPalette.contrastRatio(c.textPrimary, c.surfaceBase);
        expect(
          ratio,
          greaterThanOrEqualTo(4.5),
          reason: '${preset.label} ($brightness) contrast $ratio < 4.5',
        );
      }
    }
  });

  test('DuskGlassSurface.blurSigmaFor clamps strictly to tier bands', () {
    expect(
      DuskGlassSurface.blurSigmaFor(
        GlassTier.standard,
        GlassQuality.full,
        blurStrength: -1,
      ),
      8,
    );
    expect(
      DuskGlassSurface.blurSigmaFor(
        GlassTier.standard,
        GlassQuality.full,
        blurStrength: 2,
      ),
      20,
    );
    expect(
      DuskGlassSurface.blurSigmaFor(
        GlassTier.standard,
        GlassQuality.balanced,
        blurStrength: 0,
      ),
      6,
    );
    expect(
      DuskGlassSurface.blurSigmaFor(
        GlassTier.standard,
        GlassQuality.balanced,
        blurStrength: 1,
      ),
      12,
    );
    expect(
      DuskGlassSurface.blurSigmaFor(
        GlassTier.heavy,
        GlassQuality.lowOverhead,
        blurStrength: 1,
      ),
      0,
    );
  });

  testWidgets('MessageBubble renders DialogueQuoteSyntax cleanly', (
    tester,
  ) async {
    await tester.pumpWidget(
      ProviderScope(
        child: MaterialApp(
          theme: DuskTheme.dark(),
          home: const Scaffold(
            body: MessageBubble(
              msgId: 'm1',
              role: MessageRoleDto.assistant,
              speakerName: 'Lyra',
              content: '她轻声说：“暮色正好。”然后转身「微笑」。*风拂过窗帘*',
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.textContaining('暮色正好'), findsOneWidget);
    expect(find.textContaining('微笑'), findsOneWidget);
    expect(find.byType(BackdropFilter), findsNothing);
  });

  testWidgets('UsageScreen renders summary totals and bucket', (tester) async {
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          coreStatusProvider.overrideWith(_ReadyCore.new),
          usageRepositoryProvider.overrideWithValue(_FakeUsageRepo()),
        ],
        child: MaterialApp(theme: DuskTheme.dark(), home: const UsageScreen()),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('用量统计'), findsOneWidget);
    expect(find.text('deepseek-flash'), findsOneWidget);
  });

  testWidgets('BackupScreen renders scope chips and local backup item', (
    tester,
  ) async {
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          coreStatusProvider.overrideWith(_ReadyCore.new),
          galleryRepositoryProvider.overrideWithValue(_FakeGalleryRepo()),
          backupStorageRepositoryProvider.overrideWithValue(
            _FakeBackupStorageRepo(),
          ),
        ],
        child: MaterialApp(theme: DuskTheme.dark(), home: const BackupScreen()),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('备份与恢复'), findsOneWidget);
    expect(find.byKey(const Key('backup_create_button')), findsOneWidget);
    expect(find.text('DuskTavern-test.dtbak'), findsOneWidget);
  });

  testWidgets('StorageScreen renders breakdown and largest chat', (
    tester,
  ) async {
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          coreStatusProvider.overrideWith(_ReadyCore.new),
          backupStorageRepositoryProvider.overrideWithValue(
            _FakeBackupStorageRepo(),
          ),
        ],
        child: MaterialApp(
          theme: DuskTheme.dark(),
          home: const StorageScreen(),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('存储占用'), findsOneWidget);
    expect(find.text('对话记录'), findsOneWidget);
    expect(find.text('测试长对话'), findsOneWidget);
  });

  testWidgets('UpdateScreen checks for updates and switches update routes', (
    tester,
  ) async {
    final repo = _FakeUpdateRepo();
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          updateRepositoryProvider.overrideWithValue(repo),
          platformBridgeProvider.overrideWithValue(_FakePlatformBridge()),
        ],
        child: MaterialApp(theme: DuskTheme.dark(), home: const UpdateScreen()),
      ),
    );
    await tester.pumpAndSettle();

    // Select EdgeOne mirror explicitly and check
    await tester.tap(find.byKey(const Key('update_source_edgeone')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('update_check_button')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('update_available_title')), findsOneWidget);
    expect(find.text('发现新版本 0.2.1+100'), findsOneWidget);
    expect(repo.lastRequest?.sourceKind, UpdateSourceKindDto.edgeOne);
    expect(repo.lastRequest?.mirrorBaseUrl, isNotEmpty);

    // Switch to GitHub route and verify request switches accordingly
    await tester.tap(find.byKey(const Key('update_source_github')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('update_check_button')));
    await tester.pumpAndSettle();
    expect(repo.lastRequest?.sourceKind, UpdateSourceKindDto.github);
    expect(repo.lastRequest?.mirrorBaseUrl, isNull);
  });

  test(
    'DuskGlassSurface.liquidGlassSettingsFor links translucency to blur and stays clearer than frosted',
    () {
      final frostedMid = DuskGlassSurface.fillAlphaFor(0.5, GlassQuality.full);
      final liquidMid = DuskGlassSurface.liquidGlassSettingsFor(
        tintColor: const Color(0xFFFFFFFF),
        opacity: 0.5,
        refraction: 0.55,
        isLight: true,
      );
      final liquidClear = DuskGlassSurface.liquidGlassSettingsFor(
        tintColor: const Color(0xFFFFFFFF),
        opacity: 1.0,
        refraction: 0.55,
        isLight: true,
      );
      final liquidFrosted = DuskGlassSurface.liquidGlassSettingsFor(
        tintColor: const Color(0xFFFFFFFF),
        opacity: 0.0,
        refraction: 0.55,
        isLight: true,
      );
      expect(liquidMid.glassColor.a, lessThan(frostedMid));
      expect(liquidClear.glassColor.a, lessThan(liquidFrosted.glassColor.a));
      expect(liquidClear.blur, lessThan(liquidFrosted.blur));
    },
  );

  testWidgets(
    'GlassSettingsScreen exposes unified translucency slider without technical status or units',
    (tester) async {
      await tester.pumpWidget(
        ProviderScope(
          child: MaterialApp(
            theme: DuskTheme.dark(),
            home: const GlassSettingsScreen(),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('glass_preview_surface')), findsOneWidget);
      expect(find.byKey(const Key('glass_backend_status_label')), findsNothing);
      expect(find.byType(Slider), findsOneWidget);
      expect(find.byKey(const Key('glass_opacity_slider')), findsOneWidget);
      expect(find.text('模糊强度'), findsNothing);
      expect(find.text('折射强度'), findsNothing);
      expect(find.textContaining('Impeller'), findsNothing);
      expect(find.textContaining('px'), findsNothing);

      await tester.tap(find.byKey(const Key('glass_style_liquid')));
      await tester.pumpAndSettle();
      expect(find.text('液态玻璃实时预览'), findsOneWidget);
      expect(find.textContaining('当前渲染：'), findsNothing);
      expect(find.textContaining('着色器'), findsNothing);
      expect(find.byType(Slider), findsOneWidget);
    },
  );

  testWidgets(
    'DeveloperOptionsScreen edits global glass refraction and resets to iOS default',
    (tester) async {
      final container = ProviderContainer(
        overrides: [coreStatusProvider.overrideWith(_ReadyCore.new)],
      );
      addTearDown(container.dispose);

      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            theme: DuskTheme.dark(),
            home: const DeveloperOptionsScreen(),
          ),
        ),
      );
      await tester.pumpAndSettle();

      final sliderFinder = find.byKey(
        const Key('developer_glass_refraction_slider'),
      );
      await tester.scrollUntilVisible(
        sliderFinder,
        250,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.pumpAndSettle();

      expect(sliderFinder, findsOneWidget);
      expect(
        container.read(glassSettingsProvider).refraction,
        closeTo(GlassSettings.defaultRefraction, 1e-6),
      );

      final slider = tester.widget<Slider>(sliderFinder);
      slider.onChanged?.call(0.90);
      await tester.pumpAndSettle();
      expect(
        container.read(glassSettingsProvider).refraction,
        closeTo(0.9, 1e-6),
      );
      expect(find.text('90%'), findsOneWidget);

      final resetFinder = find.byKey(
        const Key('developer_glass_refraction_reset'),
      );
      await tester.ensureVisible(resetFinder);
      await tester.pumpAndSettle();
      await tester.tap(resetFinder);
      await tester.pumpAndSettle();
      expect(
        container.read(glassSettingsProvider).refraction,
        closeTo(GlassSettings.defaultRefraction, 1e-6),
      );
      expect(find.text('55%'), findsOneWidget);
    },
  );

  test('startIsoForUsageRange computes local midnight converted to UTC', () {
    final todayIso = startIsoForUsageRange(UsageRangePreset.today)!;
    final todayLocal = DateTime.parse(todayIso).toLocal();
    final now = DateTime.now();
    expect(todayIso.endsWith('Z'), isTrue);
    expect(todayLocal.year, now.year);
    expect(todayLocal.month, now.month);
    expect(todayLocal.day, now.day);
    expect(todayLocal.hour, 0);
    expect(todayLocal.minute, 0);
    expect(todayLocal.second, 0);

    final monthIso = startIsoForUsageRange(UsageRangePreset.thisMonth)!;
    final monthLocal = DateTime.parse(monthIso).toLocal();
    expect(monthLocal.day, 1);
    expect(monthLocal.hour, 0);
    expect(monthLocal.minute, 0);
  });
}
