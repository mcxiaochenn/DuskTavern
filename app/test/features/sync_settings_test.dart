import 'dart:async';

import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/sync_provider.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/features/settings/sync/sync_settings_screen.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

class _FakeSyncRepository implements SyncRepository {
  _FakeSyncRepository({
    BackendCapabilityDto? capability,
    List<SyncDeviceDto>? devices,
  }) : capability =
           capability ??
           const BackendCapabilityDto(
             supportsStrongEtag: true,
             supportsIfNoneMatch: true,
             supportsIfMatch: true,
             recommendedMode: SyncConcurrencyModeDto.nativeCas,
             detail: 'native CAS supported',
           ),
       devices = devices ?? const <SyncDeviceDto>[];

  BackendCapabilityDto capability;
  List<SyncDeviceDto> devices;
  final List<String> cancelledJobIds = <String>[];
  final List<SyncRunRequestDto> startedRequests = <SyncRunRequestDto>[];
  final List<String> revokedDeviceIds = <String>[];
  StreamController<SyncProgressEventDto>? activeStream;
  bool autoEmitEmptyFinish = false;

  @override
  Future<BackendCapabilityDto> probeSyncBackend({
    required SyncEndpointDto config,
    required String secret,
  }) async {
    return capability;
  }

  @override
  Stream<SyncProgressEventDto> startSync(SyncRunRequestDto req) {
    startedRequests.add(req);
    if (autoEmitEmptyFinish) {
      return Stream<SyncProgressEventDto>.fromIterable(<SyncProgressEventDto>[
        SyncProgressEventDto(
          kind: SyncProgressKindDto.finished,
          jobId: 'job-auto',
          done: 1,
          total: 1,
          summary: SyncRunSummaryDto(
            pulledBlobs: 0,
            pushedBlobs: 1,
            skippedBlobs: 0,
            pulledEntities: 0,
            pushedEntities: 1,
            mergedChats: 0,
            conflictsCreated: 0,
            casRetries: 0,
            gcDeleted: 0,
            fullReconcileTriggered: false,
            readOnlyMode: false,
            remoteGcEpoch: BigInt.from(1),
            vaultId: 'vault-1',
            changedPaths: const <String>[],
          ),
        ),
      ]);
    }
    final controller = StreamController<SyncProgressEventDto>();
    activeStream = controller;
    return controller.stream;
  }

  @override
  Future<bool> cancelJob(String jobId) async {
    cancelledJobIds.add(jobId);
    return true;
  }

  @override
  Future<List<SyncDeviceDto>> listSyncDevices({
    SyncEndpointDto? config,
    String? secret,
  }) async {
    return devices;
  }

  @override
  Future<BigInt> revokeSyncDevice({
    required SyncEndpointDto config,
    required String secret,
    required String deviceId,
  }) async {
    revokedDeviceIds.add(deviceId);
    devices =
        devices
            .map(
              (d) =>
                  d.deviceId == deviceId
                      ? SyncDeviceDto(
                        deviceId: d.deviceId,
                        deviceName: d.deviceName,
                        gcEpoch: d.gcEpoch + BigInt.one,
                        lastSeenAt: d.lastSeenAt,
                        revoked: true,
                        isLocal: d.isLocal,
                      )
                      : d,
            )
            .toList();
    return BigInt.from(2);
  }
}

class _NoopAuditLogRepository implements AuditLogRepository {
  @override
  Future<bool> appendClientLog(ClientAuditLogInputDto entry) async => true;

  @override
  Future<AuditLogPolicyDto> getPolicy() async =>
      const AuditLogPolicyDto(enabled: false);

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
  Future<AuditLogPruneResultDto> pruneLogs() async =>
      const AuditLogPruneResultDto(removedCount: 0, remainingCount: 0);

  @override
  Future<int> clearLogs() async => 0;

  @override
  Future<String> exportJsonl() async => '';
}

class _FakeCoreStatusNotifier extends CoreStatusNotifier {
  @override
  Future<CoreStatus> build() async => const CoreStatus(
    initialized: true,
    coreVersion: '0.3.0',
    deviceId: 'dev-local',
    activeJobs: 0,
  );
}

Future<void> _pumpSyncScreen(
  WidgetTester tester, {
  required SharedPreferences prefs,
  required InMemorySecretBackend secretBackend,
  required _FakeSyncRepository repo,
  Duration debounce = const Duration(seconds: 15),
}) async {
  tester.view.physicalSize = const Size(1280, 1800);
  tester.view.devicePixelRatio = 1.0;
  addTearDown(tester.view.reset);

  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        sharedPreferencesProvider.overrideWithValue(prefs),
        secretStorageBackendProvider.overrideWithValue(secretBackend),
        coreStatusProvider.overrideWith(_FakeCoreStatusNotifier.new),
        auditLogRepositoryProvider.overrideWithValue(_NoopAuditLogRepository()),
        syncRepositoryProvider.overrideWithValue(repo),
        syncPostReplyDebounceDurationProvider.overrideWithValue(debounce),
      ],
      child: MaterialApp(
        theme: DuskTheme.dark(),
        home: const SyncSettingsScreen(),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test(
    'CredentialStore sync secret uses dusk.sync.secret.sync_secret_ slot',
    () async {
      final backend = InMemorySecretBackend();
      final store = CredentialStore(secretBackend: backend);

      expect(
        CredentialStore.syncSecretKeyFor('default'),
        'dusk.sync.secret.sync_secret_default',
      );
      expect(await store.hasSyncSecret('default'), isFalse);

      await store.writeSyncSecret('default', 'super-secret-token');
      expect(await store.hasSyncSecret('default'), isTrue);
      expect(await store.readSyncSecret('default'), 'super-secret-token');
      expect(
        backend.debugSnapshot.containsKey(
          'dusk.sync.secret.sync_secret_default',
        ),
        isTrue,
      );

      await store.deleteSyncSecret('default');
      expect(await store.hasSyncSecret('default'), isFalse);
      expect(await store.readSyncSecret('default'), isNull);

      expect(
        () => CredentialStore.validateSyncEndpointUrl(
          'https://user:pass@dav.example.com/dav/',
        ),
        throwsA(
          isA<ArgumentError>().having(
            (e) => e.toString(),
            'does not leak password',
            isNot(contains('pass')),
          ),
        ),
      );
      expect(
        () => CredentialStore.validateSyncEndpointUrl(
          'https://dav.example.com/dav/?token=SECRET_Q',
        ),
        throwsA(
          isA<ArgumentError>().having(
            (e) => e.toString(),
            'does not leak query token',
            isNot(contains('SECRET_Q')),
          ),
        ),
      );
      expect(
        () => CredentialStore.validateSyncEndpointUrl(
          'https://dav.example.com/dav/#frag_secret',
        ),
        throwsA(
          isA<ArgumentError>().having(
            (e) => e.toString(),
            'does not leak fragment',
            isNot(contains('frag_secret')),
          ),
        ),
      );
    },
  );

  testWidgets(
    'quick templates populate Jianguoyun, Cloudflare R2, and Aliyun OSS',
    (tester) async {
      SharedPreferences.setMockInitialValues(<String, Object>{});
      final prefs = await SharedPreferences.getInstance();
      final secretBackend = InMemorySecretBackend();
      final repo = _FakeSyncRepository();

      await _pumpSyncScreen(
        tester,
        prefs: prefs,
        secretBackend: secretBackend,
        repo: repo,
      );

      // 1) Jianguoyun WebDAV
      await tester.tap(find.byKey(const Key('sync_template_jianguoyun')));
      await tester.pumpAndSettle();
      var endpoint = tester.widget<TextField>(
        find.byKey(const Key('sync_endpoint_field')),
      );
      expect(endpoint.controller?.text, 'https://dav.jianguoyun.com/dav/');
      expect(find.byKey(const Key('sync_bucket_field')), findsNothing);

      // 2) Cloudflare R2
      await tester.tap(find.byKey(const Key('sync_template_cloudflareR2')));
      await tester.pumpAndSettle();
      endpoint = tester.widget<TextField>(
        find.byKey(const Key('sync_endpoint_field')),
      );
      var region = tester.widget<TextField>(
        find.byKey(const Key('sync_region_field')),
      );
      expect(
        endpoint.controller?.text,
        'https://<account-id>.r2.cloudflarestorage.com',
      );
      expect(region.controller?.text, 'auto');
      expect(find.byKey(const Key('sync_bucket_field')), findsOneWidget);

      // 3) Aliyun OSS
      await tester.tap(find.byKey(const Key('sync_template_aliyunOss')));
      await tester.pumpAndSettle();
      endpoint = tester.widget<TextField>(
        find.byKey(const Key('sync_endpoint_field')),
      );
      region = tester.widget<TextField>(
        find.byKey(const Key('sync_region_field')),
      );
      expect(endpoint.controller?.text, 'https://oss-cn-hangzhou.aliyuncs.com');
      expect(region.controller?.text, 'oss-cn-hangzhou');
      final pathStyleSwitch = tester.widget<SwitchListTile>(
        find.byKey(const Key('sync_path_style_switch')),
      );
      expect(pathStyleSwitch.value, isFalse);
    },
  );

  testWidgets(
    'probe displays friendly badges without ETag/HTTP 412/CAS jargon',
    (tester) async {
      SharedPreferences.setMockInitialValues(<String, Object>{});
      final prefs = await SharedPreferences.getInstance();
      final secretBackend = InMemorySecretBackend();
      final repo = _FakeSyncRepository();

      await _pumpSyncScreen(
        tester,
        prefs: prefs,
        secretBackend: secretBackend,
        repo: repo,
      );

      await tester.tap(find.byKey(const Key('sync_template_jianguoyun')));
      await tester.enterText(
        find.byKey(const Key('sync_username_field')),
        'alice@example.com',
      );
      await tester.enterText(
        find.byKey(const Key('sync_secret_field')),
        'app-password-123',
      );
      await tester.pumpAndSettle();

      // Standard concurrent mode badge
      await tester.tap(find.byKey(const Key('sync_probe_button')));
      await tester.pumpAndSettle();
      expect(find.text('已就绪 · 标准并发同步'), findsOneWidget);
      expect(find.textContaining('ETag'), findsNothing);
      expect(find.textContaining('CAS'), findsNothing);
      expect(find.textContaining('412'), findsNothing);

      // Compatible queue mode badge
      repo.capability = const BackendCapabilityDto(
        supportsStrongEtag: false,
        supportsIfNoneMatch: false,
        supportsIfMatch: false,
        recommendedMode: SyncConcurrencyModeDto.immutableManifestLog,
        detail: 'fallback manifest log',
      );
      await tester.tap(find.byKey(const Key('sync_probe_button')));
      await tester.pumpAndSettle();
      expect(find.text('已就绪 · 兼容安全队列模式'), findsOneWidget);
      expect(find.textContaining('ETag'), findsNothing);
      expect(find.textContaining('CAS'), findsNothing);
    },
  );

  testWidgets(
    'saving config stores secret exclusively in SecretStorageBackend',
    (tester) async {
      SharedPreferences.setMockInitialValues(<String, Object>{});
      final prefs = await SharedPreferences.getInstance();
      final secretBackend = InMemorySecretBackend();
      final repo = _FakeSyncRepository();

      await _pumpSyncScreen(
        tester,
        prefs: prefs,
        secretBackend: secretBackend,
        repo: repo,
      );

      const secretValue = 'VERY_PRIVATE_SYNC_PASSWORD_999';
      await tester.tap(find.byKey(const Key('sync_template_jianguoyun')));
      await tester.enterText(
        find.byKey(const Key('sync_username_field')),
        'alice@example.com',
      );
      await tester.enterText(
        find.byKey(const Key('sync_secret_field')),
        secretValue,
      );
      await tester.tap(find.byKey(const Key('sync_save_button')));
      await tester.pumpAndSettle();

      expect(
        secretBackend.debugSnapshot['dusk.sync.secret.sync_secret_default'],
        secretValue,
      );
      final rawPrefs = prefs.getString(kSyncConfigPrefsKey) ?? '';
      expect(rawPrefs, isNotEmpty);
      expect(rawPrefs, isNot(contains(secretValue)));
      expect(rawPrefs, isNot(contains('VERY_PRIVATE')));
      for (final key in prefs.getKeys()) {
        expect(prefs.get(key).toString(), isNot(contains(secretValue)));
      }
    },
  );

  testWidgets('sync progress stream advances and cancel triggers cancelJob', (
    tester,
  ) async {
    SharedPreferences.setMockInitialValues(<String, Object>{});
    final prefs = await SharedPreferences.getInstance();
    final secretBackend = InMemorySecretBackend(<String, String>{
      'dusk.sync.secret.sync_secret_default': 'pw-123',
    });
    final repo = _FakeSyncRepository();

    await _pumpSyncScreen(
      tester,
      prefs: prefs,
      secretBackend: secretBackend,
      repo: repo,
    );

    await tester.tap(find.byKey(const Key('sync_template_jianguoyun')));
    await tester.tap(find.byKey(const Key('sync_save_button')));
    await tester.pumpAndSettle();

    // Start sync
    await tester.tap(find.byKey(const Key('sync_now_button')));
    await tester.pump();
    expect(repo.activeStream, isNotNull);

    repo.activeStream!.add(
      const SyncProgressEventDto(
        kind: SyncProgressKindDto.pulling,
        jobId: 'sync-job-42',
        done: 3,
        total: 10,
        path: 'vault/characters/alice.json',
      ),
    );
    await tester.pump();
    expect(find.text('正在接收远端更新…'), findsOneWidget);
    expect(find.text('3 / 10'), findsOneWidget);

    // Click cancel -> triggers cancelJob('sync-job-42')
    await tester.tap(find.byKey(const Key('sync_cancel_button')));
    await tester.pump();
    expect(repo.cancelledJobIds, <String>['sync-job-42']);

    repo.activeStream!.add(
      const SyncProgressEventDto(
        kind: SyncProgressKindDto.cancelled,
        jobId: 'sync-job-42',
        done: 3,
        total: 10,
      ),
    );
    await repo.activeStream!.close();
    await tester.pumpAndSettle();
    expect(find.text('已取消同步'), findsOneWidget);
  });

  testWidgets('device list supports revoking old device with confirmation', (
    tester,
  ) async {
    SharedPreferences.setMockInitialValues(<String, Object>{});
    final prefs = await SharedPreferences.getInstance();
    final secretBackend = InMemorySecretBackend(<String, String>{
      'dusk.sync.secret.sync_secret_default': 'pw-123',
    });
    final repo = _FakeSyncRepository(
      devices: <SyncDeviceDto>[
        SyncDeviceDto(
          deviceId: 'dev-local',
          deviceName: '本机 Windows',
          gcEpoch: BigInt.from(1),
          lastSeenAt: '2026-12-30 12:00',
          revoked: false,
          isLocal: true,
        ),
        SyncDeviceDto(
          deviceId: 'dev-old-phone',
          deviceName: '旧手机',
          gcEpoch: BigInt.from(1),
          lastSeenAt: '2026-11-01 09:30',
          revoked: false,
          isLocal: false,
        ),
      ],
    );

    await _pumpSyncScreen(
      tester,
      prefs: prefs,
      secretBackend: secretBackend,
      repo: repo,
    );

    await tester.tap(find.byKey(const Key('sync_template_jianguoyun')));
    await tester.tap(find.byKey(const Key('sync_save_button')));
    await tester.pumpAndSettle();

    expect(find.text('本机 Windows'), findsOneWidget);
    expect(find.text('旧手机'), findsOneWidget);
    expect(find.byKey(const Key('sync_revoke_dev-local')), findsNothing);

    await tester.tap(find.byKey(const Key('sync_revoke_dev-old-phone')));
    await tester.pumpAndSettle();
    expect(
      find.descendant(
        of: find.byType(AlertDialog),
        matching: find.textContaining('全量核对数据'),
      ),
      findsOneWidget,
    );

    await tester.tap(find.text('确认移除'));
    await tester.pumpAndSettle();
    expect(repo.revokedDeviceIds, <String>['dev-old-phone']);
    expect(find.textContaining('已移除'), findsOneWidget);
    expect(find.byKey(const Key('sync_revoke_dev-old-phone')), findsNothing);
  });

  testWidgets(
    'saving invalid URL with embedded password does not leak secret to logs',
    (tester) async {
      DuskDiagnosticLog.clearForTest();
      SharedPreferences.setMockInitialValues(<String, Object>{});
      final prefs = await SharedPreferences.getInstance();
      final secretBackend = InMemorySecretBackend();
      final repo = _FakeSyncRepository();

      await _pumpSyncScreen(
        tester,
        prefs: prefs,
        secretBackend: secretBackend,
        repo: repo,
      );

      const leakedPw = 'SUPER_LEAK_GUARD_PW';
      await tester.enterText(
        find.byKey(const Key('sync_endpoint_field')),
        'https://alice:$leakedPw@dav.example.com/dav/',
      );
      await tester.tap(find.byKey(const Key('sync_save_button')));
      await tester.pumpAndSettle();

      for (final entry in DuskDiagnosticLog.entries) {
        expect(entry.detail, isNot(contains(leakedPw)));
      }
    },
  );

  testWidgets(
    'clear secret works even with invalid draft URL and preserves saved config',
    (tester) async {
      SharedPreferences.setMockInitialValues(<String, Object>{});
      final prefs = await SharedPreferences.getInstance();
      final secretBackend = InMemorySecretBackend(<String, String>{
        'dusk.sync.secret.sync_secret_default': 'pw-to-clear',
      });
      final repo = _FakeSyncRepository();

      await _pumpSyncScreen(
        tester,
        prefs: prefs,
        secretBackend: secretBackend,
        repo: repo,
      );

      await tester.tap(find.byKey(const Key('sync_template_jianguoyun')));
      await tester.tap(find.byKey(const Key('sync_save_button')));
      await tester.pumpAndSettle();

      // Put an invalid draft URL, then clear the saved secret.
      await tester.enterText(
        find.byKey(const Key('sync_endpoint_field')),
        'not-a-valid-url',
      );
      await tester.tap(find.byKey(const Key('sync_clear_secret_button')));
      await tester.pumpAndSettle();

      expect(
        secretBackend.debugSnapshot.containsKey(
          'dusk.sync.secret.sync_secret_default',
        ),
        isFalse,
      );
      expect(prefs.getString(kSyncConfigPrefsKey), contains('jianguoyun'));
    },
  );

  test(
    'draft probe does not overwrite saved capability mode, and changing endpoint clears stale mode',
    () async {
      SharedPreferences.setMockInitialValues(<String, Object>{});
      final prefs = await SharedPreferences.getInstance();
      final secretBackend = InMemorySecretBackend(<String, String>{
        'dusk.sync.secret.sync_secret_default': 'pw-123',
      });
      final repo = _FakeSyncRepository()..autoEmitEmptyFinish = true;

      final container = ProviderContainer(
        overrides: [
          sharedPreferencesProvider.overrideWithValue(prefs),
          secretStorageBackendProvider.overrideWithValue(secretBackend),
          coreStatusProvider.overrideWith(_FakeCoreStatusNotifier.new),
          syncRepositoryProvider.overrideWithValue(repo),
        ],
      );
      addTearDown(container.dispose);

      final notifier = container.read(syncControllerProvider.notifier);
      repo.capability = const BackendCapabilityDto(
        supportsStrongEtag: false,
        supportsIfNoneMatch: false,
        supportsIfMatch: false,
        recommendedMode: SyncConcurrencyModeDto.immutableManifestLog,
        detail: 'manifest log',
      );
      await notifier.saveConfig(
        const SyncSettingsConfig(
          protocol: SyncProtocolDto.webDav,
          endpoint: 'https://dav-a.example.com/dav/',
        ),
      );
      await notifier.probeConnection();
      expect(
        container.read(syncControllerProvider).config.lastCapabilityMode,
        SyncConcurrencyModeDto.immutableManifestLog,
      );

      // Probe a different draft endpoint returning nativeCas.
      repo.capability = const BackendCapabilityDto(
        supportsStrongEtag: true,
        supportsIfNoneMatch: true,
        supportsIfMatch: true,
        recommendedMode: SyncConcurrencyModeDto.nativeCas,
        detail: 'draft native CAS',
      );
      await notifier.probeConnection(
        draftConfig: const SyncSettingsConfig(
          protocol: SyncProtocolDto.webDav,
          endpoint: 'https://dav-b.example.com/dav/',
        ),
      );

      // Saved config must still keep immutableManifestLog.
      expect(
        container.read(syncControllerProvider).config.lastCapabilityMode,
        SyncConcurrencyModeDto.immutableManifestLog,
      );
      await notifier.startManualSync();
      expect(
        repo.startedRequests.last.concurrencyMode,
        SyncConcurrencyModeDto.immutableManifestLog,
      );

      // Saving a completely different endpoint C clears stale capability mode.
      await notifier.saveConfig(
        const SyncSettingsConfig(
          protocol: SyncProtocolDto.webDav,
          endpoint: 'https://dav-c.example.com/dav/',
        ),
      );
      expect(
        container.read(syncControllerProvider).config.lastCapabilityMode,
        isNull,
      );
      expect(container.read(syncControllerProvider).probeCapability, isNull);
    },
  );

  test(
    'triggerStartupSync runs once, cancel-before-jobId cancels on non-terminal event, and error/conflict states work',
    () async {
      SharedPreferences.setMockInitialValues(<String, Object>{});
      final prefs = await SharedPreferences.getInstance();
      final secretBackend = InMemorySecretBackend(<String, String>{
        'dusk.sync.secret.sync_secret_default': 'pw-123',
      });
      final repo = _FakeSyncRepository();

      final container = ProviderContainer(
        overrides: [
          sharedPreferencesProvider.overrideWithValue(prefs),
          secretStorageBackendProvider.overrideWithValue(secretBackend),
          coreStatusProvider.overrideWith(_FakeCoreStatusNotifier.new),
          syncRepositoryProvider.overrideWithValue(repo),
        ],
      );
      addTearDown(container.dispose);

      final notifier = container.read(syncControllerProvider.notifier);
      await notifier.saveConfig(
        const SyncSettingsConfig(
          protocol: SyncProtocolDto.webDav,
          endpoint: 'https://dav.jianguoyun.com/dav/',
          autoSyncOnStartup: true,
        ),
      );

      // Start via triggerStartupSync (first call) and cancel before jobId arrives.
      final startupFuture = notifier.triggerStartupSync();
      await Future<void>.delayed(Duration.zero);
      await notifier.cancelActiveSync();
      repo.activeStream!.add(
        const SyncProgressEventDto(
          kind: SyncProgressKindDto.conflictDetected,
          jobId: 'job-early',
          done: 0,
          total: 2,
          conflictFile: 'alice.conflict.json',
        ),
      );
      repo.activeStream!.add(
        const SyncProgressEventDto(
          kind: SyncProgressKindDto.error,
          jobId: 'job-early',
          done: 0,
          total: 2,
          error: DuskError(
            code: DuskErrorCode.networkUnreachable,
            messageKey: 'error.network',
            detail: 'raw socket error',
            retryable: true,
          ),
        ),
      );
      await startupFuture;

      expect(repo.cancelledJobIds, <String>['job-early']);
      expect(container.read(syncControllerProvider).detectedConflicts, 1);
      expect(container.read(syncControllerProvider).phase, SyncRunPhase.error);
      expect(
        container.read(syncControllerProvider).lastErrorMessage,
        isNot(contains('raw socket')),
      );

      // Second triggerStartupSync is a one-shot no-op.
      final beforeCount = repo.startedRequests.length;
      await notifier.triggerStartupSync();
      expect(repo.startedRequests.length, beforeCount);
    },
  );

  testWidgets('light theme renders readonly capability badge cleanly', (
    tester,
  ) async {
    SharedPreferences.setMockInitialValues(<String, Object>{});
    final prefs = await SharedPreferences.getInstance();
    final secretBackend = InMemorySecretBackend();
    final repo = _FakeSyncRepository(
      capability: const BackendCapabilityDto(
        supportsStrongEtag: false,
        supportsIfNoneMatch: false,
        supportsIfMatch: false,
        recommendedMode: SyncConcurrencyModeDto.singleWriterReadOnly,
        detail: 'readonly',
      ),
    );

    tester.view.physicalSize = const Size(1280, 1800);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          sharedPreferencesProvider.overrideWithValue(prefs),
          secretStorageBackendProvider.overrideWithValue(secretBackend),
          coreStatusProvider.overrideWith(_FakeCoreStatusNotifier.new),
          syncRepositoryProvider.overrideWithValue(repo),
        ],
        child: MaterialApp(
          theme: DuskTheme.light(),
          home: const SyncSettingsScreen(),
        ),
      ),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const Key('sync_template_jianguoyun')));
    await tester.enterText(
      find.byKey(const Key('sync_secret_field')),
      'pw-readonly',
    );
    await tester.tap(find.byKey(const Key('sync_probe_button')));
    await tester.pumpAndSettle();

    expect(find.text('已连接 · 只读保护模式'), findsOneWidget);
  });

  test(
    'post-reply debounce triggers background sync once after idle window',
    () async {
      SharedPreferences.setMockInitialValues(<String, Object>{});
      final prefs = await SharedPreferences.getInstance();
      final secretBackend = InMemorySecretBackend(<String, String>{
        'dusk.sync.secret.sync_secret_default': 'pw-123',
      });
      final repo = _FakeSyncRepository()..autoEmitEmptyFinish = true;

      final container = ProviderContainer(
        overrides: [
          sharedPreferencesProvider.overrideWithValue(prefs),
          secretStorageBackendProvider.overrideWithValue(secretBackend),
          coreStatusProvider.overrideWith(_FakeCoreStatusNotifier.new),
          syncRepositoryProvider.overrideWithValue(repo),
          syncPostReplyDebounceDurationProvider.overrideWithValue(
            const Duration(milliseconds: 50),
          ),
        ],
      );
      addTearDown(container.dispose);

      final notifier = container.read(syncControllerProvider.notifier);
      await notifier.saveConfig(
        const SyncSettingsConfig(
          protocol: SyncProtocolDto.webDav,
          endpoint: 'https://dav.jianguoyun.com/dav/',
          autoSyncAfterReply: true,
        ),
      );

      notifier.schedulePostReplySync();
      await Future<void>.delayed(const Duration(milliseconds: 25));
      notifier.schedulePostReplySync(); // resets debounce
      expect(repo.startedRequests, isEmpty);

      await Future<void>.delayed(const Duration(milliseconds: 90));
      expect(repo.startedRequests.length, 1);
    },
  );
}
