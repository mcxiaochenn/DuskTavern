import 'dart:typed_data';

import 'package:dusk_tavern/app.dart';
import 'package:dusk_tavern/core/platform/device_info_service.dart';
import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/providers/regex_sandbox_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/providers/world_info_provider.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/features/settings/widgets/regex_script_editor_sheet.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

class _FakeCoreStatusNotifier extends CoreStatusNotifier {
  @override
  Future<CoreStatus> build() async => const CoreStatus(
    initialized: true,
    coreVersion: '0.3.0',
    deviceId: 't15-test-device',
    activeJobs: 0,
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

class _StubAuditLogRepository implements AuditLogRepository {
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
      const ListModelsResultDto(models: <ProviderModelDto>[], latencyMs: 10);

  @override
  Future<ProviderVerifyResultDto> verifyConnection(
    ProviderProbeRequestDto req,
  ) async => const ProviderVerifyResultDto(
    ok: true,
    latencyMs: 10,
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
        deviceModel: 'Stub Device',
        osName: 'Android 版本',
        osVersion: '16',
        osBuild: 'StubOS',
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

class _StubSettingsRepository implements SettingsRepository {
  @override
  Future<List<PersonaDto>> listPersonas() async => const <PersonaDto>[];

  @override
  Future<PersonaDto> upsertPersona(PersonaDto dto) async => dto;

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
    rebuiltAt: '2026-12-31T00:00:00.000Z',
  );
}

class _StubChatRepository implements ChatRepository {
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

class _RecordingFileTransfer implements CharacterFileTransfer {
  String? savedCharxName;
  Uint8List? savedCharxBytes;

  @override
  Future<PickedCharacterFile?> pickImportFile() async => null;

  @override
  Future<PickedCharacterFile?> pickAvatarImage() async => null;

  @override
  Future<String?> saveExportedPng({
    required String suggestedFileName,
    required Uint8List pngBytes,
  }) async => '/tmp/$suggestedFileName';

  @override
  Future<String?> saveExportedCharx({
    required String suggestedFileName,
    required Uint8List charxBytes,
  }) async {
    savedCharxName = suggestedFileName;
    savedCharxBytes = charxBytes;
    return '/tmp/$suggestedFileName';
  }
}

class _RecordingGalleryRepository implements GalleryRepository {
  final Map<String, CharacterDetailDto> details =
      <String, CharacterDetailDto>{};
  CharacterDetailDto? lastSavedCharacter;
  String? lastCharxExportId;
  List<String> nextCharxWarnings = const <String>[];
  int charxExportCalls = 0;

  void seed(CharacterDetailDto detail) {
    details[detail.id] = detail;
  }

  @override
  Future<List<CharacterSummaryDto>> listCharacters({
    String? query,
    String? tag,
  }) async => details.values
      .map(
        (d) => CharacterSummaryDto(
          id: d.id,
          name: d.name,
          avatarBlob: d.avatarBlob,
          tags: d.tags,
          updatedHlc: d.updatedAt,
        ),
      )
      .toList(growable: false);

  @override
  Future<CharacterDetailDto> getCharacter(String id) async {
    final detail = details[id];
    if (detail == null) {
      throw StateError('Character not found: $id');
    }
    return detail;
  }

  @override
  Future<CharacterDetailDto> upsertCharacter(CharacterDetailDto dto) async {
    details[dto.id] = dto;
    lastSavedCharacter = dto;
    return dto;
  }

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
  Future<ExportCharxResultDto> exportCharacterCharx({
    required String id,
  }) async {
    charxExportCalls += 1;
    lastCharxExportId = id;
    return ExportCharxResultDto(
      charxBytes: Uint8List.fromList(<int>[80, 75, 3, 4, 20, 0]),
      warnings: nextCharxWarnings,
      assetCount: 2,
    );
  }

  @override
  Future<void> deleteCharacter(String id) async {
    details.remove(id);
  }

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

class _RecordingWorldInfoRepository implements WorldInfoRepository {
  final Map<String, WorldInfoDto> books = <String, WorldInfoDto>{};
  WorldInfoDto? lastSavedBook;

  void seed(WorldInfoDto book) {
    books[book.id] = book;
  }

  @override
  Future<List<WorldInfoSummaryDto>> listWorldInfos() async => books.values
      .map(
        (b) => WorldInfoSummaryDto(
          id: b.id,
          name: b.name,
          entryCount: b.entries.length,
          updatedHlc: b.updatedAt,
        ),
      )
      .toList(growable: false);

  @override
  Future<WorldInfoDto> getWorldInfo(String id) async {
    final book = books[id];
    if (book == null) {
      throw StateError('WorldInfo not found: $id');
    }
    return book;
  }

  @override
  Future<WorldInfoDto> upsertWorldInfo(WorldInfoDto dto) async {
    final saved = WorldInfoDto(
      id: dto.id,
      name: dto.name,
      description: dto.description,
      scanDepth: dto.scanDepth,
      tokenBudget: dto.tokenBudget,
      recursiveScanning: dto.recursiveScanning,
      maxRecursionSteps: dto.maxRecursionSteps,
      entries: dto.entries,
      extensionsJson: dto.extensionsJson,
      updatedAt: '2026-12-31T00:00:00.000Z',
    );
    books[saved.id] = saved;
    lastSavedBook = saved;
    return saved;
  }

  @override
  Future<void> deleteWorldInfo(String id) async {
    books.remove(id);
  }
}

class _FakeRegexSandbox implements RegexSandboxGateway {
  RegexScriptDto? lastScript;
  String? lastSampleText;
  RegexPlacementDto? lastPlacement;
  int? lastDepth;
  RegexTestResultDto nextResult = RegexTestResultDto(
    outputText: '',
    matched: false,
    elapsedUs: BigInt.zero,
    diagnostics: <EngineDiagnosticDto>[],
  );

  @override
  Future<RegexTestResultDto> testScript({
    required RegexScriptDto script,
    required String sampleText,
    required RegexPlacementDto placement,
    required int depth,
  }) async {
    lastScript = script;
    lastSampleText = sampleText;
    lastPlacement = placement;
    lastDepth = depth;
    return nextResult;
  }
}

CharacterDetailDto _sampleCharacter({
  List<RegexScriptDto> regexScripts = const <RegexScriptDto>[],
}) {
  return CharacterDetailDto(
    id: 'char-1',
    rev: BigInt.one,
    updatedAt: '2026-12-31T00:00:00.000Z',
    name: 'Nyx',
    description: 'A calm archivist.',
    personality: 'Kind',
    scenario: 'Dusk Tavern',
    firstMes: 'Hello from Nyx!',
    mesExample: '',
    systemPrompt: '',
    postHistoryInstructions: '',
    alternateGreetings: const <String>[],
    groupOnlyGreetings: const <String>[],
    creator: 'Author',
    characterVersion: '1.0',
    creatorNotes: '',
    tags: const <String>['noir'],
    sourceSpec: 'chara_card_v3',
    boundWorldInfoIds: const <String>[],
    assets: const <CharacterAssetDto>[],
    regexScripts: regexScripts,
    extensionsJson: '{}',
  );
}

WorldInfoDto _sampleBook() {
  return const WorldInfoDto(
    id: 'wi-1',
    name: 'Lorebook',
    description: '',
    scanDepth: 4,
    tokenBudget: 1024,
    recursiveScanning: false,
    maxRecursionSteps: 3,
    entries: <WorldInfoEntryDto>[
      WorldInfoEntryDto(
        uid: 'entry-1',
        comment: '酒馆设定',
        enabled: true,
        constant: false,
        keys: <String>['酒馆'],
        secondaryKeys: <String>[],
        selectiveLogic: SelectiveLogicDto.andAny,
        useRegex: false,
        caseSensitive: false,
        matchWholeWords: false,
        content: '暮光酒馆位于河岸。',
        position: WorldInfoPositionDto.beforeChar,
        depth: 4,
        role: MessageRoleDto.system,
        order: 100,
        priority: 10,
        probability: 100,
        excludeRecursion: false,
        preventRecursion: false,
        sticky: 0,
        cooldown: 0,
        delay: 0,
        extensionsJson: '{}',
      ),
    ],
    extensionsJson: '{}',
    updatedAt: '2026-12-31T00:00:00.000Z',
  );
}

class _SheetResult {
  RegexScriptDto? value;
}

class _SheetHost extends StatefulWidget {
  const _SheetHost({required this.result, this.initial});

  final _SheetResult result;
  final RegexScriptDto? initial;

  @override
  State<_SheetHost> createState() => _SheetHostState();
}

class _SheetHostState extends State<_SheetHost> {
  @override
  Widget build(BuildContext context) {
    return Column(
      mainAxisAlignment: MainAxisAlignment.center,
      children: <Widget>[
        TextButton(
          key: const Key('open_regex_sheet'),
          onPressed: () async {
            final edited = await showRegexScriptEditorSheet(
              context,
              initial: widget.initial,
            );
            widget.result.value = edited;
            if (mounted) {
              setState(() {});
            }
          },
          child: const Text('open'),
        ),
        Text('result:${widget.result.value?.scriptName ?? 'none'}'),
      ],
    );
  }
}

int _parseTrailingInt(String text) {
  final match = RegExp(r'(\d+)').firstMatch(text);
  return int.parse(match!.group(1)!);
}

void main() {
  group('Regex script editor sheet & sandbox', () {
    Future<_SheetResult> pumpSheet(
      WidgetTester tester, {
      required _FakeRegexSandbox sandbox,
      RegexScriptDto? initial,
    }) async {
      final result = _SheetResult();
      tester.view.physicalSize = const Size(1000, 2600);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [regexSandboxGatewayProvider.overrideWithValue(sandbox)],
          child: MaterialApp(
            home: Scaffold(body: _SheetHost(result: result, initial: initial)),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('open_regex_sheet')));
      await tester.pumpAndSettle();
      return result;
    }

    testWidgets(
      'creates a rule, previews replacement in the sandbox, and surfaces unsupported/budget banners',
      (tester) async {
        final sandbox =
            _FakeRegexSandbox()
              ..nextResult = RegexTestResultDto(
                outputText: 'bar bar',
                matched: true,
                elapsedUs: BigInt.zero,
                diagnostics: <EngineDiagnosticDto>[],
              );

        final result = await pumpSheet(tester, sandbox: sandbox);

        await tester.enterText(
          find.byKey(const Key('regex_sheet_name_field')),
          '隐藏标记',
        );
        await tester.enterText(
          find.byKey(const Key('regex_sheet_find_field')),
          '/foo/g',
        );
        await tester.enterText(
          find.byKey(const Key('regex_sheet_replace_field')),
          'bar',
        );
        await tester.tap(
          find.byKey(const Key('regex_sheet_placement_aiOutput')),
        );
        await tester.pumpAndSettle();
        await tester.tap(
          find.byKey(const Key('regex_sheet_track_displayOnly')),
        );
        await tester.pumpAndSettle();
        await tester.enterText(
          find.byKey(const Key('regex_sheet_min_depth_field')),
          '2',
        );

        await tester.enterText(
          find.byKey(const Key('regex_sheet_sample_field')),
          'foo foo',
        );
        await tester.tap(
          find.byKey(const Key('regex_sandbox_placement_aiOutput')),
        );
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('regex_sheet_run_button')));
        await tester.pumpAndSettle();

        expect(sandbox.lastSampleText, 'foo foo');
        expect(sandbox.lastPlacement, RegexPlacementDto.aiOutput);
        expect(sandbox.lastDepth, 2);
        expect(sandbox.lastScript!.disabled, isFalse);
        expect(sandbox.lastScript!.displayOnly, isTrue);
        expect(
          find.byKey(const Key('regex_sheet_result_status')),
          findsOneWidget,
        );
        expect(find.text('已命中并完成替换'), findsOneWidget);
        expect(find.text('bar bar'), findsOneWidget);

        // Unsupported syntax diagnostic must show a plain-language banner.
        sandbox.nextResult = RegexTestResultDto(
          outputText: 'foo foo',
          matched: false,
          elapsedUs: BigInt.zero,
          diagnostics: <EngineDiagnosticDto>[
            EngineDiagnosticDto(
              code: 'RegexUnsupported',
              sourceId: 'regex-1',
              detail: 'unsupported flag y',
            ),
          ],
        );
        await tester.tap(find.byKey(const Key('regex_sheet_run_button')));
        await tester.pumpAndSettle();
        expect(
          find.byKey(const Key('regex_sheet_diag_unsupported')),
          findsOneWidget,
        );
        expect(find.textContaining('暂不支持的语法'), findsOneWidget);

        // Budget exceeded diagnostic must show the safety banner.
        sandbox.nextResult = RegexTestResultDto(
          outputText: 'foo foo',
          matched: false,
          elapsedUs: BigInt.zero,
          diagnostics: <EngineDiagnosticDto>[
            EngineDiagnosticDto(
              code: 'RegexBudgetExceeded',
              sourceId: 'regex-1',
              detail: 'backtrack limit exceeded',
            ),
          ],
        );
        await tester.tap(find.byKey(const Key('regex_sheet_run_button')));
        await tester.pumpAndSettle();
        expect(
          find.byKey(const Key('regex_sheet_diag_budget')),
          findsOneWidget,
        );
        expect(find.textContaining('以防卡顿'), findsOneWidget);

        await tester.tap(find.byKey(const Key('regex_sheet_save_button')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('regex_sheet_name_field')), findsNothing);

        final saved = result.value!;
        expect(saved.scriptName, '隐藏标记');
        expect(saved.findRegex, '/foo/g');
        expect(saved.replaceString, 'bar');
        expect(saved.placement, <RegexPlacementDto>[
          RegexPlacementDto.aiOutput,
        ]);
        expect(saved.displayOnly, isTrue);
        expect(saved.promptOnly, isFalse);
        expect(saved.disabled, isFalse);
        expect(saved.minDepth, 2);
        expect(saved.maxDepth, isNull);
        expect(saved.id, isNotEmpty);
        expect(saved.extensionsJson, '{}');
      },
    );

    testWidgets('editing an existing rule preserves id and extensions', (
      tester,
    ) async {
      final sandbox = _FakeRegexSandbox();
      const initial = RegexScriptDto(
        id: 'regex-existing',
        scriptName: '旧规则',
        findRegex: '/a/g',
        replaceString: 'b',
        placement: <RegexPlacementDto>[RegexPlacementDto.userInput],
        disabled: true,
        displayOnly: false,
        promptOnly: true,
        minDepth: 1,
        maxDepth: 5,
        extensionsJson: '{"keep":true}',
      );

      final result = await pumpSheet(
        tester,
        sandbox: sandbox,
        initial: initial,
      );

      expect(find.text('旧规则'), findsOneWidget);
      await tester.enterText(
        find.byKey(const Key('regex_sheet_name_field')),
        '新规则',
      );
      await tester.tap(find.byKey(const Key('regex_sheet_save_button')));
      await tester.pumpAndSettle();

      final saved = result.value!;
      expect(saved.scriptName, '新规则');
      expect(saved.id, 'regex-existing');
      expect(saved.extensionsJson, '{"keep":true}');
      expect(saved.promptOnly, isTrue);
      expect(saved.displayOnly, isFalse);
      expect(saved.minDepth, 1);
      expect(saved.maxDepth, 5);
      expect(saved.placement, <RegexPlacementDto>[RegexPlacementDto.userInput]);
      // The rule was disabled on open; the switch must round-trip it.
      expect(saved.disabled, isTrue);
    });

    testWidgets('rejects empty name, empty pattern, and empty scope', (
      tester,
    ) async {
      final sandbox = _FakeRegexSandbox();
      await pumpSheet(tester, sandbox: sandbox);

      await tester.tap(find.byKey(const Key('regex_sheet_save_button')));
      await tester.pumpAndSettle();
      expect(find.text('请填写规则名称。'), findsOneWidget);

      await tester.enterText(
        find.byKey(const Key('regex_sheet_name_field')),
        '规则',
      );
      await tester.tap(find.byKey(const Key('regex_sheet_save_button')));
      await tester.pumpAndSettle();
      expect(find.text('请填写匹配规则。'), findsOneWidget);

      await tester.enterText(
        find.byKey(const Key('regex_sheet_find_field')),
        'foo',
      );
      await tester.tap(find.byKey(const Key('regex_sheet_save_button')));
      await tester.pumpAndSettle();
      expect(find.text('请至少选择一个作用范围。'), findsOneWidget);
    });
  });

  group('Character .charx export, regex management, and World Info editor', () {
    Future<void> pumpFullApp(
      WidgetTester tester, {
      required _RecordingGalleryRepository galleryRepo,
      required _RecordingWorldInfoRepository wiRepo,
      required _RecordingFileTransfer fileTransfer,
      required SharedPreferences prefs,
      Size size = const Size(1280, 2200),
    }) async {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            sharedPreferencesProvider.overrideWithValue(prefs),
            coreStatusProvider.overrideWith(_FakeCoreStatusNotifier.new),
            galleryRepositoryProvider.overrideWithValue(galleryRepo),
            chatRepositoryProvider.overrideWithValue(_StubChatRepository()),
            worldInfoRepositoryProvider.overrideWithValue(wiRepo),
            settingsRepositoryProvider.overrideWithValue(
              _StubSettingsRepository(),
            ),
            auditLogRepositoryProvider.overrideWithValue(
              _StubAuditLogRepository(),
            ),
            providerProbeGatewayProvider.overrideWithValue(_StubProbeGateway()),
            platformBridgeProvider.overrideWithValue(_StubPlatformBridge()),
            presetRepositoryProvider.overrideWithValue(_StubPresetRepository()),
            characterFileTransferProvider.overrideWithValue(fileTransfer),
            secretStorageBackendProvider.overrideWithValue(
              InMemorySecretBackend(),
            ),
          ],
          child: const DuskTavernApp(),
        ),
      );
      await tester.pumpAndSettle();
    }

    testWidgets(
      'character detail exports a .charx archive through the file saver',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final galleryRepo =
            _RecordingGalleryRepository()
              ..seed(_sampleCharacter())
              ..nextCharxWarnings = const <String>['某个资源缺失，已跳过'];
        final wiRepo = _RecordingWorldInfoRepository()..seed(_sampleBook());
        final fileTransfer = _RecordingFileTransfer();

        await pumpFullApp(
          tester,
          galleryRepo: galleryRepo,
          wiRepo: wiRepo,
          fileTransfer: fileTransfer,
          prefs: prefs,
        );

        await tester.tap(find.byKey(const Key('gallery_card_char-1')));
        await tester.pumpAndSettle();

        await tester.tap(find.byKey(const Key('char_export_charx_button')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('charx_export_confirm_button')));
        await tester.pumpAndSettle();

        expect(galleryRepo.charxExportCalls, 1);
        expect(galleryRepo.lastCharxExportId, 'char-1');

        // Warnings must be surfaced before saving.
        expect(find.byKey(const Key('charx_warnings_dialog')), findsOneWidget);
        await tester.tap(
          find.byKey(const Key('charx_warnings_proceed_button')),
        );
        await tester.pumpAndSettle();

        expect(fileTransfer.savedCharxName, 'Nyx.charx');
        expect(fileTransfer.savedCharxBytes, isNotNull);
        expect(fileTransfer.savedCharxBytes!.length, 6);
      },
    );

    testWidgets(
      'character editor adds, toggles, and deletes regex scripts and persists them',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final galleryRepo =
            _RecordingGalleryRepository()..seed(_sampleCharacter());
        final wiRepo = _RecordingWorldInfoRepository()..seed(_sampleBook());
        final fileTransfer = _RecordingFileTransfer();

        await pumpFullApp(
          tester,
          galleryRepo: galleryRepo,
          wiRepo: wiRepo,
          fileTransfer: fileTransfer,
          prefs: prefs,
        );

        await tester.tap(find.byKey(const Key('gallery_card_char-1')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('char_edit_button')));
        await tester.pumpAndSettle();

        expect(find.text('还没有规则。点击「新增规则」添加第一条。'), findsOneWidget);

        await tester.tap(find.byKey(const Key('char_editor_add_regex_button')));
        await tester.pumpAndSettle();
        await tester.enterText(
          find.byKey(const Key('regex_sheet_name_field')),
          '隐藏标记',
        );
        await tester.enterText(
          find.byKey(const Key('regex_sheet_find_field')),
          '/foo/g',
        );
        await tester.enterText(
          find.byKey(const Key('regex_sheet_replace_field')),
          'bar',
        );
        await tester.tap(
          find.byKey(const Key('regex_sheet_placement_userInput')),
        );
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('regex_sheet_save_button')));
        await tester.pumpAndSettle();

        expect(
          find.byKey(const Key('char_editor_regex_row_0')),
          findsOneWidget,
        );

        await tester.tap(find.byKey(const Key('char_editor_save_button')));
        await tester.pumpAndSettle();

        final saved = galleryRepo.lastSavedCharacter!;
        expect(saved.regexScripts.length, 1);
        expect(saved.regexScripts.single.scriptName, '隐藏标记');
        expect(saved.regexScripts.single.findRegex, '/foo/g');
        expect(saved.regexScripts.single.disabled, isFalse);
        expect(saved.regexScripts.single.placement, <RegexPlacementDto>[
          RegexPlacementDto.userInput,
        ]);

        // Re-open editor, toggle the rule off, then delete it.
        await tester.tap(find.byKey(const Key('char_edit_button')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('char_editor_regex_toggle_0')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('char_editor_save_button')));
        await tester.pumpAndSettle();
        expect(
          galleryRepo.lastSavedCharacter!.regexScripts.single.disabled,
          isTrue,
        );

        await tester.tap(find.byKey(const Key('char_edit_button')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('char_editor_regex_delete_0')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('char_editor_save_button')));
        await tester.pumpAndSettle();
        expect(galleryRepo.lastSavedCharacter!.regexScripts, isEmpty);
      },
    );

    testWidgets(
      'world info editor persists recursion, regex keys, probability, and temporal controls',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final galleryRepo =
            _RecordingGalleryRepository()..seed(_sampleCharacter());
        final wiRepo = _RecordingWorldInfoRepository()..seed(_sampleBook());
        final fileTransfer = _RecordingFileTransfer();

        await pumpFullApp(
          tester,
          galleryRepo: galleryRepo,
          wiRepo: wiRepo,
          fileTransfer: fileTransfer,
          prefs: prefs,
        );

        await tester.tap(find.byKey(const Key('nav_dest_world_info')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('world_info_card_wi-1')));
        await tester.pumpAndSettle();

        await tester.tap(find.byKey(const Key('world_info_recursive_switch')));
        await tester.pumpAndSettle();
        await tester.drag(
          find.byKey(const Key('world_info_max_recursion_slider')),
          const Offset(200, 0),
        );
        await tester.pumpAndSettle();
        final stepsLabel =
            tester
                .widget<Text>(
                  find.byKey(const Key('world_info_max_recursion_label')),
                )
                .data!;
        final expectedSteps = _parseTrailingInt(stepsLabel);
        expect(expectedSteps, greaterThan(3));

        await tester.tap(find.byKey(const Key('world_info_entry_card_0')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('wi_entry_use_regex_switch')));
        await tester.pumpAndSettle();
        await tester.drag(
          find.byKey(const Key('wi_entry_probability_slider')),
          const Offset(-150, 0),
        );
        await tester.pumpAndSettle();
        final probabilityLabel =
            tester
                .widget<Text>(
                  find.byKey(const Key('wi_entry_probability_label')),
                )
                .data!;
        final expectedProbability = _parseTrailingInt(probabilityLabel);
        expect(expectedProbability, lessThan(100));

        await tester.tap(
          find.byKey(const Key('wi_entry_exclude_recursion_switch')),
        );
        await tester.pumpAndSettle();
        await tester.tap(
          find.byKey(const Key('wi_entry_prevent_recursion_switch')),
        );
        await tester.pumpAndSettle();
        await tester.enterText(
          find.byKey(const Key('wi_entry_sticky_field')),
          '3',
        );
        await tester.enterText(
          find.byKey(const Key('wi_entry_cooldown_field')),
          '2',
        );
        await tester.enterText(
          find.byKey(const Key('wi_entry_delay_field')),
          '1',
        );
        await tester.tap(find.byKey(const Key('wi_entry_save_button')));
        await tester.pumpAndSettle();

        await tester.tap(find.byKey(const Key('world_info_save_button')));
        await tester.pumpAndSettle();

        final saved = wiRepo.lastSavedBook!;
        expect(saved.recursiveScanning, isTrue);
        expect(saved.maxRecursionSteps, expectedSteps);
        final entry = saved.entries.single;
        expect(entry.useRegex, isTrue);
        expect(entry.probability, expectedProbability);
        expect(entry.excludeRecursion, isTrue);
        expect(entry.preventRecursion, isTrue);
        expect(entry.sticky, 3);
        expect(entry.cooldown, 2);
        expect(entry.delay, 1);
        // Untouched fields must be preserved.
        expect(entry.uid, 'entry-1');
        expect(entry.content, '暮光酒馆位于河岸。');
      },
    );
  });
}
