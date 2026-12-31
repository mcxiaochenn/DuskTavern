import 'dart:io';

import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/core/providers/conflict_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/router/adaptive_scaffold.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/features/settings/settings_screen.dart';
import 'package:dusk_tavern/features/settings/sync/conflict_center_screen.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';

const String _kFileName = 'character_aria.conflict.devB.1735003600000.json';

class _FakeConflictRepository implements ConflictRepository {
  _FakeConflictRepository({
    List<ConflictSummaryDto>? conflicts,
    Map<String, ConflictDetailDto>? details,
  }) : conflicts = conflicts ?? <ConflictSummaryDto>[],
       details = details ?? <String, ConflictDetailDto>{};

  List<ConflictSummaryDto> conflicts;
  final Map<String, ConflictDetailDto> details;
  final List<(String, ConflictResolutionDto)> resolutions =
      <(String, ConflictResolutionDto)>[];
  int listCalls = 0;

  @override
  Future<List<ConflictSummaryDto>> listConflicts() async {
    listCalls++;
    return List<ConflictSummaryDto>.unmodifiable(conflicts);
  }

  @override
  Future<ConflictDetailDto> getConflictDetail({
    required String fileName,
  }) async {
    final detail = details[fileName];
    if (detail == null) {
      throw StateError('unknown conflict archive');
    }
    return detail;
  }

  @override
  Future<void> resolveConflict({
    required String fileName,
    required ConflictResolutionDto resolution,
  }) async {
    resolutions.add((fileName, resolution));
    conflicts = conflicts
        .where((c) => c.fileName != fileName)
        .toList(growable: false);
  }
}

class _StubChatRepository implements ChatRepository {
  _StubChatRepository({this.chats = const <ChatSummaryDto>[]});

  final List<ChatSummaryDto> chats;

  @override
  Future<List<ChatSummaryDto>> listChats({String? characterId}) async => chats;

  @override
  Future<ChatMetaDto> createChat({
    required String characterId,
    String? personaId,
    String? presetId,
  }) => throw UnimplementedError();

  @override
  Future<void> deleteChat(String chatId) async {}

  @override
  Future<ChatTreeDto> getChatTree(String chatId) async => ChatTreeDto(
    meta: ChatMetaDto(
      id: chatId,
      title: '合并候选对话',
      characterId: 'char-1',
      extraWorldInfoIds: const <String>[],
      authorNote: const AuthorNoteDto(
        content: '',
        depth: 0,
        role: MessageRoleDto.system,
        enabled: false,
      ),
      messageCount: BigInt.from(1),
      lastMessagePreview: '',
      updatedAt: '2026-12-30T12:00:00Z',
      summary: const ChatStorySummaryDto(
        enabled: false,
        content: '',
        injectDepth: 4,
        autoEveryNTurns: 0,
      ),
    ),
    messages: <ChatMessageDto>[
      ChatMessageDto(
        id: 'msg-1',
        rev: BigInt.one,
        createdAt: '2026-12-30T12:00:00Z',
        updatedAt: '2026-12-30T12:00:00Z',
        role: MessageRoleDto.assistant,
        speakerName: '艾莉娅',
        activeSwipe: 0,
        swipes: const <MessageSwipeDto>[
          MessageSwipeDto(
            swipeId: 'swipe-1',
            content: '本机回复',
            createdAt: '2026-12-30T12:00:00Z',
          ),
          MessageSwipeDto(
            swipeId: 'swipe-2',
            content: '远端回复',
            createdAt: '2026-12-30T12:05:00Z',
            conflictOrigin: 'devB@1735003600000',
          ),
        ],
        isHidden: false,
      ),
    ],
    activePathIds: const <String>['msg-1'],
  );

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
  Future<ReasoningOverrideDto?> getChatGenerationOverride(
    String chatId,
  ) async => null;

  @override
  Future<void> setChatGenerationOverride(
    String chatId,
    ReasoningOverrideDto? overrideDto,
  ) async {}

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

class _StubSettingsRepository implements SettingsRepository {
  @override
  Future<List<PersonaDto>> listPersonas() async => const <PersonaDto>[];

  @override
  Future<PersonaDto> upsertPersona(PersonaDto dto) =>
      throw UnimplementedError();

  @override
  Future<void> deletePersona(String id) async {}

  @override
  Future<RebuildStatsDto> rebuildLocalIndex() async => const RebuildStatsDto(
    characters: 0,
    personas: 0,
    worldInfos: 0,
    presets: 0,
    chats: 0,
    groupChats: 0,
    messagesIndexed: 0,
    conflicts: 0,
    rebuiltAt: '2026-12-30T00:00:00.000Z',
  );
}

class _StubPresetRepository implements PresetRepository {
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

ConflictSummaryDto _summary({String fileName = _kFileName}) {
  return ConflictSummaryDto(
    fileName: fileName,
    entityType: 'character',
    entityId: 'aria',
    relPath: 'conflicts/$fileName',
    detectedAt: '2026-12-30T12:00:00Z',
  );
}

ConflictDetailDto _detail({String fileName = _kFileName}) {
  return ConflictDetailDto(
    fileName: fileName,
    entityType: 'character',
    entityId: 'aria',
    currentJson:
        '{"name":"艾莉娅","description":"本机描述","updated_at":"2026-12-30T10:00:00Z"}',
    incomingJson:
        '{"name":"艾莉娅","description":"远端描述","updated_at":"2026-12-30T12:00:00Z"}',
    currentName: '艾莉娅',
    incomingName: '艾莉娅',
    currentUpdatedAt: '2026-12-30T10:00:00Z',
    incomingUpdatedAt: '2026-12-30T12:00:00Z',
    incomingDeviceShort: 'devB',
    detectedAt: '2026-12-30T12:00:00Z',
  );
}

ProviderContainer _createContainer({
  required ConflictRepository conflictRepository,
  ChatRepository? chatRepository,
}) {
  return ProviderContainer(
    overrides: [
      coreStatusProvider.overrideWith(_FakeCoreStatusNotifier.new),
      conflictRepositoryProvider.overrideWithValue(conflictRepository),
      chatRepositoryProvider.overrideWithValue(
        chatRepository ?? _StubChatRepository(),
      ),
      auditLogRepositoryProvider.overrideWithValue(_NoopAuditLogRepository()),
      settingsRepositoryProvider.overrideWithValue(_StubSettingsRepository()),
      presetRepositoryProvider.overrideWithValue(_StubPresetRepository()),
      secretStorageBackendProvider.overrideWithValue(InMemorySecretBackend()),
    ],
  );
}

Future<ProviderContainer> _pumpConflictCenter(
  WidgetTester tester, {
  required ConflictRepository conflictRepository,
  ChatRepository? chatRepository,
  Size size = const Size(1280, 1800),
}) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1.0;
  addTearDown(tester.view.reset);

  final container = _createContainer(
    conflictRepository: conflictRepository,
    chatRepository: chatRepository,
  );
  addTearDown(container.dispose);

  await tester.pumpWidget(
    UncontrolledProviderScope(
      container: container,
      child: MaterialApp(
        theme: DuskTheme.dark(),
        home: const ConflictCenterScreen(),
      ),
    ),
  );
  await tester.pumpAndSettle();
  return container;
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('renders a clear empty state when no conflict is pending', (
    tester,
  ) async {
    final repo = _FakeConflictRepository();

    final container = await _pumpConflictCenter(
      tester,
      conflictRepository: repo,
    );

    expect(find.byKey(const Key('conflict_empty_state')), findsOneWidget);
    expect(find.text('当前没有待处理冲突'), findsOneWidget);
    expect(find.byKey(const Key('conflict_summary_badge')), findsNothing);
    expect(container.read(unresolvedConflictCountProvider), 0);
  });

  testWidgets(
    'main navigation and settings entry show the unresolved conflict badge',
    (tester) async {
      tester.view.physicalSize = const Size(390, 844);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      final repo = _FakeConflictRepository(
        conflicts: <ConflictSummaryDto>[
          _summary(),
          _summary(fileName: 'b.json'),
        ],
        details: <String, ConflictDetailDto>{_kFileName: _detail()},
      );

      final container = _createContainer(conflictRepository: repo);
      addTearDown(container.dispose);

      final router = GoRouter(
        initialLocation: '/settings',
        routes: <RouteBase>[
          StatefulShellRoute.indexedStack(
            builder: (context, state, navigationShell) {
              return AdaptiveScaffold(
                navigationShell: navigationShell,
                branchNavigatorKeys: <GlobalKey<NavigatorState>>[
                  GlobalKey<NavigatorState>(),
                  GlobalKey<NavigatorState>(),
                  GlobalKey<NavigatorState>(),
                  GlobalKey<NavigatorState>(),
                ],
                currentUriPath: state.uri.path,
              );
            },
            branches: <StatefulShellBranch>[
              StatefulShellBranch(
                routes: <RouteBase>[
                  GoRoute(
                    path: '/gallery',
                    builder: (context, state) => const SizedBox.shrink(),
                  ),
                ],
              ),
              StatefulShellBranch(
                routes: <RouteBase>[
                  GoRoute(
                    path: '/chat',
                    builder: (context, state) => const SizedBox.shrink(),
                  ),
                ],
              ),
              StatefulShellBranch(
                routes: <RouteBase>[
                  GoRoute(
                    path: '/world-info',
                    builder: (context, state) => const SizedBox.shrink(),
                  ),
                ],
              ),
              StatefulShellBranch(
                routes: <RouteBase>[
                  GoRoute(
                    path: '/settings',
                    builder: (context, state) => const SettingsScreen(),
                  ),
                ],
              ),
            ],
          ),
        ],
      );
      addTearDown(router.dispose);

      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp.router(
            theme: DuskTheme.dark(),
            routerConfig: router,
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(container.read(unresolvedConflictCountProvider), 2);
      expect(find.byKey(const Key('nav_conflict_badge')), findsOneWidget);
      expect(
        find.byKey(const Key('settings_sync_conflict_badge')),
        findsOneWidget,
      );
      expect(find.text('有 2 项冲突待处理'), findsOneWidget);
    },
  );

  testWidgets(
    'conflict center compares current and archived versions field by field',
    (tester) async {
      final repo = _FakeConflictRepository(
        conflicts: <ConflictSummaryDto>[_summary()],
        details: <String, ConflictDetailDto>{_kFileName: _detail()},
      );

      await _pumpConflictCenter(tester, conflictRepository: repo);

      expect(find.byKey(const Key('conflict_summary_badge')), findsOneWidget);
      await tester.tap(find.byKey(Key('conflict_item_$_kFileName')));
      await tester.pumpAndSettle();

      expect(find.text('本机当前生效版本'), findsOneWidget);
      expect(find.text('同步归档副本'), findsOneWidget);
      expect(find.text('共 2 处内容不同'), findsOneWidget);
      expect(
        find.byKey(const Key('conflict_field_description_current')),
        findsOneWidget,
      );
      expect(
        find.byKey(const Key('conflict_field_description_incoming')),
        findsOneWidget,
      );
      expect(find.text('本机描述'), findsOneWidget);
      expect(find.text('远端描述'), findsOneWidget);
      expect(find.text('devB'), findsOneWidget);
    },
  );

  for (final resolution in ConflictResolutionDto.values) {
    testWidgets(
      'resolving with ${resolution.name} calls resolveConflict and updates the pending count',
      (tester) async {
        final repo = _FakeConflictRepository(
          conflicts: <ConflictSummaryDto>[_summary()],
          details: <String, ConflictDetailDto>{_kFileName: _detail()},
        );

        final container = await _pumpConflictCenter(
          tester,
          conflictRepository: repo,
        );
        expect(container.read(unresolvedConflictCountProvider), 1);

        await tester.tap(find.byKey(Key('conflict_item_$_kFileName')));
        await tester.pumpAndSettle();

        final actionKey = switch (resolution) {
          ConflictResolutionDto.keepCurrent => 'conflict_action_keep_current',
          ConflictResolutionDto.acceptIncoming =>
            'conflict_action_accept_incoming',
          ConflictResolutionDto.duplicateAsNew =>
            'conflict_action_duplicate_as_new',
        };
        await tester.tap(find.byKey(Key('${actionKey}_$_kFileName')));
        await tester.pumpAndSettle();
        if (resolution == ConflictResolutionDto.keepCurrent) {
          await tester.tap(find.text('确认保留'));
          await tester.pumpAndSettle();
        } else if (resolution == ConflictResolutionDto.acceptIncoming) {
          await tester.tap(find.text('确认采用'));
          await tester.pumpAndSettle();
        }

        expect(repo.resolutions, hasLength(1));
        expect(repo.resolutions.single.$1, _kFileName);
        expect(repo.resolutions.single.$2, resolution);
        expect(container.read(unresolvedConflictCountProvider), 0);
        expect(find.byKey(const Key('conflict_empty_state')), findsOneWidget);
        expect(find.byKey(const Key('conflict_summary_badge')), findsNothing);
      },
    );
  }

  testWidgets('conflict list subtree contains no per-item blur layer', (
    tester,
  ) async {
    final repo = _FakeConflictRepository(
      conflicts: <ConflictSummaryDto>[_summary()],
      details: <String, ConflictDetailDto>{_kFileName: _detail()},
    );

    await _pumpConflictCenter(tester, conflictRepository: repo);
    await tester.tap(find.byKey(Key('conflict_item_$_kFileName')));
    await tester.pumpAndSettle();

    final listFinder = find.byKey(const Key('conflict_center_list'));
    expect(listFinder, findsOneWidget);
    expect(
      find.descendant(of: listFinder, matching: find.byType(BackdropFilter)),
      findsNothing,
    );
  });

  test('conflict center source declares no blur layer at all', () {
    final source =
        File(
          'lib/features/settings/sync/conflict_center_screen.dart',
        ).readAsStringSync();
    expect(source.contains('BackdropFilter'), isFalse);
  });

  test('computeConflictFieldDiffs falls back to raw content comparison', () {
    final diffs = computeConflictFieldDiffs(
      currentJson: 'not-json-current',
      incomingJson: 'not-json-incoming',
    );
    expect(diffs, hasLength(1));
    expect(diffs.single.field, '整体内容');
    expect(diffs.single.isChanged, isTrue);

    final identical = computeConflictFieldDiffs(
      currentJson: '{"a":1}',
      incomingJson: '{"a":1}',
    );
    expect(identical, hasLength(1));
    expect(identical.single.field, 'a');
    expect(identical.single.isChanged, isFalse);
  });

  test('conflict origin sessions surface merged candidate replies', () async {
    final container = _createContainer(
      conflictRepository: _FakeConflictRepository(),
      chatRepository: _StubChatRepository(
        chats: <ChatSummaryDto>[
          ChatSummaryDto(
            id: 'chat-1',
            title: '合并候选对话',
            characterId: 'char-1',
            messageCount: BigInt.from(2),
            lastMessagePreview: '',
            updatedHlc: '1735003600000-0000-devB',
          ),
        ],
      ),
    );
    addTearDown(container.dispose);

    final chats = await container.read(conflictOriginChatsProvider.future);
    expect(chats, hasLength(1));
    expect(chats.single.chatId, 'chat-1');
    expect(chats.single.mergedReplyCount, 1);
    expect(chats.single.latestOrigin, 'devB@1735003600000');
  });
}
