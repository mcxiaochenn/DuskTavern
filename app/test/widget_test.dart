import 'dart:typed_data';

import 'package:dusk_tavern/app.dart';
import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/providers/world_info_provider.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

class _EmptyPresetRepo implements PresetRepository {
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
      deviceId: 'test-device',
      activeJobs: 0,
    );
  }
}

class _EmptyAuditLogRepo implements AuditLogRepository {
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

class _EmptyGalleryRepo implements GalleryRepository {
  @override
  Future<List<CharacterSummaryDto>> listCharacters({
    String? query,
    String? tag,
  }) async => const <CharacterSummaryDto>[];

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

class _EmptyWorldInfoRepo implements WorldInfoRepository {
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

class _EmptySettingsRepo implements SettingsRepository {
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
    rebuiltAt: '2026-12-23T00:00:00.000Z',
  );
}

class _EmptyChatRepo implements ChatRepository {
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
  testWidgets('App launches into DuskTavern shell smoke test', (
    WidgetTester tester,
  ) async {
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          coreStatusProvider.overrideWith(_MockCoreStatusNotifier.new),
          galleryRepositoryProvider.overrideWithValue(_EmptyGalleryRepo()),
          chatRepositoryProvider.overrideWithValue(_EmptyChatRepo()),
          worldInfoRepositoryProvider.overrideWithValue(_EmptyWorldInfoRepo()),
          settingsRepositoryProvider.overrideWithValue(_EmptySettingsRepo()),
          auditLogRepositoryProvider.overrideWithValue(_EmptyAuditLogRepo()),
          presetRepositoryProvider.overrideWithValue(_EmptyPresetRepo()),
          secretStorageBackendProvider.overrideWithValue(
            InMemorySecretBackend(),
          ),
        ],
        child: const DuskTavernApp(),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('角色库'), findsOneWidget);
  });

  test('coreStatusProvider supports override without native library', () async {
    final container = ProviderContainer(
      overrides: [coreStatusProvider.overrideWith(_MockCoreStatusNotifier.new)],
    );
    addTearDown(container.dispose);

    final status = await container.read(coreStatusProvider.future);
    expect(status.initialized, isTrue);
    expect(status.coreVersion, '0.1.1');
    expect(status.deviceId, 'test-device');
    expect(status.activeJobs, 0);
  });

  test('watchHeartbeat emits DuskError for non-positive intervalMs', () async {
    final stream = watchHeartbeat(intervalMs: 0, maxTicks: 1);
    await expectLater(
      stream,
      emitsError(
        isA<DuskError>().having(
          (e) => e.code,
          'code',
          DuskErrorCode.invalidInput,
        ),
      ),
    );
  });

  test('watchHeartbeat emits DuskError for negative maxTicks', () async {
    final stream = watchHeartbeat(intervalMs: 100, maxTicks: -1);
    await expectLater(
      stream,
      emitsError(
        isA<DuskError>().having(
          (e) => e.code,
          'code',
          DuskErrorCode.invalidInput,
        ),
      ),
    );
  });

  test('watchHeartbeat forwards events from streamFactory', () async {
    final stream = watchHeartbeat(
      intervalMs: 50,
      maxTicks: 2,
      streamFactory: ({required BigInt intervalMs, required int maxTicks}) {
        expect(intervalMs, BigInt.from(50));
        expect(maxTicks, 2);
        return Stream.fromIterable([
          CoreHeartbeat(jobId: 'j1', seq: BigInt.one, timestampMs: 1000),
          CoreHeartbeat(jobId: 'j1', seq: BigInt.from(2), timestampMs: 1050),
        ]);
      },
    );

    final items = await stream.toList();
    expect(items.length, 2);
    expect(items.first.seq, BigInt.one);
    expect(items.last.seq, BigInt.from(2));
  });
}
