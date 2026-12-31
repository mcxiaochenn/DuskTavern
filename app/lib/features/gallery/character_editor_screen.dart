import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/features/gallery/gallery_screen.dart';
import 'package:dusk_tavern/features/settings/widgets/regex_script_editor_sheet.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Manual character card creation (`/gallery/new`) and editor (`/gallery/:charId/edit`).
///
/// Persists all changes via Rust `upsert_character` & `put_blob_bytes` while
/// preserving unrecognized community `extensionsJson`, `assets`, and bindings.
class CharacterEditorScreen extends ConsumerStatefulWidget {
  const CharacterEditorScreen({super.key, this.characterId});

  /// Null or empty when creating a brand-new character manually.
  final String? characterId;

  bool get isCreating => characterId == null || characterId!.trim().isEmpty;

  @override
  ConsumerState<CharacterEditorScreen> createState() =>
      _CharacterEditorScreenState();
}

class _CharacterEditorScreenState extends ConsumerState<CharacterEditorScreen> {
  final TextEditingController _nameController = TextEditingController();
  final TextEditingController _nicknameController = TextEditingController();
  final TextEditingController _tagsController = TextEditingController();
  final TextEditingController _descriptionController = TextEditingController();
  final TextEditingController _personalityController = TextEditingController();
  final TextEditingController _scenarioController = TextEditingController();
  final TextEditingController _firstMesController = TextEditingController();
  final TextEditingController _mesExampleController = TextEditingController();
  final TextEditingController _systemPromptController = TextEditingController();
  final TextEditingController _postHistoryController = TextEditingController();
  final TextEditingController _creatorController = TextEditingController();
  final TextEditingController _versionController = TextEditingController();
  final TextEditingController _creatorNotesController = TextEditingController();

  final List<TextEditingController> _altGreetingControllers =
      <TextEditingController>[];

  List<RegexScriptDto> _regexScripts = <RegexScriptDto>[];

  CharacterDetailDto? _loadedSource;
  String? _avatarBlob;
  bool _dirty = false;
  bool _isSaving = false;
  bool _isUploadingAvatar = false;
  bool _showAdvanced = false;
  String? _nameError;

  @override
  void initState() {
    super.initState();
    if (!widget.isCreating) {
      final existing = ref.read(characterDetailProvider(widget.characterId!));
      if (existing case AsyncData(:final value)) {
        _applyDetailToControllers(value);
      }
    }
  }

  @override
  void dispose() {
    _nameController.dispose();
    _nicknameController.dispose();
    _tagsController.dispose();
    _descriptionController.dispose();
    _personalityController.dispose();
    _scenarioController.dispose();
    _firstMesController.dispose();
    _mesExampleController.dispose();
    _systemPromptController.dispose();
    _postHistoryController.dispose();
    _creatorController.dispose();
    _versionController.dispose();
    _creatorNotesController.dispose();
    for (final c in _altGreetingControllers) {
      c.dispose();
    }
    super.dispose();
  }

  void _applyDetailToControllers(CharacterDetailDto detail) {
    if (_loadedSource != null && _loadedSource!.id == detail.id) {
      if (_dirty || _loadedSource!.rev == detail.rev) {
        return;
      }
    }
    _loadedSource = detail;
    _avatarBlob = detail.avatarBlob;
    _nameController.text = detail.name;
    _nicknameController.text = detail.nickname ?? '';
    _tagsController.text = detail.tags.join(', ');
    _descriptionController.text = detail.description;
    _personalityController.text = detail.personality;
    _scenarioController.text = detail.scenario;
    _firstMesController.text = detail.firstMes;
    _mesExampleController.text = detail.mesExample;
    _systemPromptController.text = detail.systemPrompt;
    _postHistoryController.text = detail.postHistoryInstructions;
    _creatorController.text = detail.creator;
    _versionController.text = detail.characterVersion;
    _creatorNotesController.text = detail.creatorNotes;

    for (final c in _altGreetingControllers) {
      c.dispose();
    }
    _altGreetingControllers
      ..clear()
      ..addAll(
        detail.alternateGreetings.map((g) => TextEditingController(text: g)),
      );
    _regexScripts = List<RegexScriptDto>.from(detail.regexScripts);
    _dirty = false;
  }

  void _markDirty() {
    if (!_dirty) {
      setState(() => _dirty = true);
    }
  }

  Future<bool> _confirmDiscardIfDirty() async {
    if (!_dirty) {
      return true;
    }
    final colors = DuskThemeColors.of(context);
    final discard = await showDialog<bool>(
      context: context,
      builder: (dialogContext) {
        return AlertDialog(
          key: const Key('char_editor_unsaved_dialog'),
          backgroundColor: colors.surfaceElevated1,
          shape: DuskRadius.squircle(
            DuskRadius.lg,
            side: BorderSide(color: colors.borderStrong),
          ),
          title: Text(
            '放弃未保存的修改？',
            style: DuskTypography.title(colors.textPrimary),
          ),
          content: Text(
            '离开后当前编辑的内容将不会保留。',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          actions: <Widget>[
            DuskPillButton(
              label: '继续编辑',
              variant: DuskPillButtonVariant.subtle,
              onPressed: () => Navigator.of(dialogContext).pop(false),
            ),
            DuskPillButton(
              key: const Key('char_editor_discard_button'),
              label: '放弃修改',
              variant: DuskPillButtonVariant.danger,
              onPressed: () => Navigator.of(dialogContext).pop(true),
            ),
          ],
        );
      },
    );
    return discard == true;
  }

  Future<void> _handleBack() async {
    final allow = await _confirmDiscardIfDirty();
    if (!allow || !mounted) {
      return;
    }
    if (widget.isCreating) {
      context.go(AppRoutes.gallery);
    } else {
      context.go(AppRoutes.galleryDetail(widget.characterId!));
    }
  }

  Future<void> _pickAvatar() async {
    if (_isUploadingAvatar) {
      return;
    }
    setState(() => _isUploadingAvatar = true);
    try {
      final picked =
          await ref.read(characterFileTransferProvider).pickAvatarImage();
      if (picked == null || !mounted) {
        return;
      }
      final ext = _extractImageExt(picked.filename);
      final blobPath = await ref
          .read(galleryProvider.notifier)
          .uploadAvatarBlob(bytes: picked.bytes, ext: ext);
      if (!mounted) {
        return;
      }
      setState(() {
        _avatarBlob = blobPath;
        _dirty = true;
      });
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('上传头像失败：${_formatError(error)}')));
    } finally {
      if (mounted) {
        setState(() => _isUploadingAvatar = false);
      }
    }
  }

  Future<void> _saveCharacter() async {
    if (_isSaving) {
      return;
    }
    final name = _nameController.text.trim();
    if (name.isEmpty) {
      setState(() => _nameError = '角色名称不能为空');
      return;
    }
    setState(() {
      _nameError = null;
      _isSaving = true;
    });

    final nicknameRaw = _nicknameController.text.trim();
    final tags = _parseTags(_tagsController.text);
    final altGreetings = _altGreetingControllers
        .map((c) => c.text.trim())
        .where((s) => s.isNotEmpty)
        .toList(growable: false);

    final src = _loadedSource;
    final dto = CharacterDetailDto(
      id: src?.id ?? '',
      rev: src?.rev ?? BigInt.zero,
      updatedAt: src?.updatedAt ?? '',
      name: name,
      nickname: nicknameRaw.isEmpty ? null : nicknameRaw,
      avatarBlob: _avatarBlob,
      description: _descriptionController.text,
      personality: _personalityController.text,
      scenario: _scenarioController.text,
      firstMes: _firstMesController.text,
      mesExample: _mesExampleController.text,
      systemPrompt: _systemPromptController.text,
      postHistoryInstructions: _postHistoryController.text,
      alternateGreetings: altGreetings,
      groupOnlyGreetings: src?.groupOnlyGreetings ?? const <String>[],
      creator: _creatorController.text.trim(),
      characterVersion: _versionController.text.trim(),
      creatorNotes: _creatorNotesController.text.trim(),
      tags: tags,
      sourceSpec: src?.sourceSpec ?? 'chara_card_v3',
      boundWorldInfoIds: src?.boundWorldInfoIds ?? const <String>[],
      assets: src?.assets ?? const <CharacterAssetDto>[],
      regexScripts: List<RegexScriptDto>.unmodifiable(_regexScripts),
      extensionsJson: src?.extensionsJson ?? '{}',
    );

    try {
      final saved = await ref.read(galleryProvider.notifier).saveCharacter(dto);
      if (!mounted) {
        return;
      }
      setState(() {
        _dirty = false;
        _isSaving = false;
      });
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            widget.isCreating ? '已创建角色「${saved.name}」' : '已保存角色「${saved.name}」',
          ),
        ),
      );
      context.go(AppRoutes.galleryDetail(saved.id));
    } catch (error) {
      if (!mounted) {
        return;
      }
      setState(() => _isSaving = false);
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('保存失败：${_formatError(error)}')));
    }
  }

  Future<void> _openRegexEditor({int? index}) async {
    final existing = index == null ? null : _regexScripts[index];
    final edited = await showRegexScriptEditorSheet(context, initial: existing);
    if (edited == null || !mounted) {
      return;
    }
    setState(() {
      if (index == null) {
        _regexScripts.add(edited);
      } else {
        _regexScripts[index] = edited;
      }
      _dirty = true;
    });
  }

  void _toggleRegexEnabled(int index, bool enabled) {
    final script = _regexScripts[index];
    setState(() {
      _regexScripts[index] = RegexScriptDto(
        id: script.id,
        scriptName: script.scriptName,
        findRegex: script.findRegex,
        replaceString: script.replaceString,
        placement: script.placement,
        disabled: !enabled,
        displayOnly: script.displayOnly,
        promptOnly: script.promptOnly,
        minDepth: script.minDepth,
        maxDepth: script.maxDepth,
        extensionsJson: script.extensionsJson,
      );
      _dirty = true;
    });
  }

  void _deleteRegexScript(int index) {
    setState(() {
      _regexScripts.removeAt(index);
      _dirty = true;
    });
  }

  List<String> _parseTags(String raw) {
    final seen = <String>{};
    final out = <String>[];
    for (final part in raw.split(RegExp(r'[,，\n]'))) {
      final t = part.trim();
      if (t.isNotEmpty && seen.add(t.toLowerCase())) {
        out.add(t);
      }
    }
    return out;
  }

  String _extractImageExt(String filename) {
    final dot = filename.lastIndexOf('.');
    if (dot >= 0 && dot < filename.length - 1) {
      final ext = filename.substring(dot + 1).trim().toLowerCase();
      if (<String>{'png', 'jpg', 'jpeg', 'webp', 'gif'}.contains(ext)) {
        return ext;
      }
    }
    return 'png';
  }

  String _formatError(Object error) {
    DuskDiagnosticLog.record(
      DuskDiagnosticEntry(
        timestamp: DateTime.now(),
        category: 'ui',
        action: 'character_editor_error',
        outcome: 'error',
        detail: error.toString(),
        errorCode: error is DuskError ? error.code.name : null,
      ),
    );
    return formatUserFriendlyError(error, fallback: '保存失败，请稍后重试。');
  }

  InputDecoration _fieldDecoration(
    DuskThemeColors colors,
    String label, {
    String? hintText,
    String? errorText,
  }) {
    return InputDecoration(
      labelText: label,
      labelStyle: DuskTypography.caption(colors.textSecondary),
      hintText: hintText,
      hintStyle: DuskTypography.bodyCompact(colors.textMuted),
      errorText: errorText,
      alignLabelWithHint: true,
      filled: true,
      fillColor: colors.surfaceElevated2,
      border: OutlineInputBorder(
        borderRadius: BorderRadius.circular(DuskRadius.sm),
        borderSide: BorderSide(color: colors.borderSubtle),
      ),
      enabledBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(DuskRadius.sm),
        borderSide: BorderSide(color: colors.borderSubtle),
      ),
      focusedBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(DuskRadius.sm),
        borderSide: BorderSide(color: colors.brandPrimary, width: 1.5),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

    if (!widget.isCreating) {
      ref.listen<AsyncValue<CharacterDetailDto>>(
        characterDetailProvider(widget.characterId!),
        (_, next) {
          if (next case AsyncData(:final value)) {
            setState(() => _applyDetailToControllers(value));
          }
        },
      );
      final detailAsync = ref.watch(
        characterDetailProvider(widget.characterId!),
      );
      if (detailAsync.isLoading && _loadedSource == null) {
        return const SafeArea(
          bottom: false,
          child: Center(child: CircularProgressIndicator()),
        );
      }
      if (detailAsync.hasError && _loadedSource == null) {
        return SafeArea(
          bottom: false,
          child: Center(
            child: Padding(
              padding: const EdgeInsets.all(DuskSpacing.pagePaddingHorizontal),
              child: SquircleCard(
                borderRadius: DuskRadius.lg,
                padding: const EdgeInsets.all(DuskSpacing.space5),
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  children: <Widget>[
                    Text(
                      '无法加载角色信息',
                      style: DuskTypography.title(colors.semanticDanger),
                    ),
                    const SizedBox(height: DuskSpacing.space2),
                    Text(
                      _formatError(detailAsync.error!),
                      style: DuskTypography.bodyCompact(colors.textSecondary),
                    ),
                    const SizedBox(height: DuskSpacing.space4),
                    DuskPillButton(
                      label: '返回角色库',
                      icon: Icons.arrow_back_rounded,
                      variant: DuskPillButtonVariant.secondary,
                      onPressed: () => context.go(AppRoutes.gallery),
                    ),
                  ],
                ),
              ),
            ),
          ),
        );
      }
    }

    final previewName =
        _nameController.text.trim().isEmpty
            ? '新角色'
            : _nameController.text.trim();

    return PopScope(
      canPop: !_dirty,
      onPopInvokedWithResult: (didPop, _) async {
        if (didPop) {
          return;
        }
        await _handleBack();
      },
      child: SafeArea(
        bottom: false,
        child: ListView(
          padding: EdgeInsets.fromLTRB(
            DuskSpacing.pagePaddingHorizontal,
            DuskSpacing.space4,
            DuskSpacing.pagePaddingHorizontal,
            bottomPadding,
          ),
          children: <Widget>[
            Center(
              child: ConstrainedBox(
                constraints: const BoxConstraints(
                  maxWidth: DuskSpacing.maxReadingWidth,
                ),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: <Widget>[
                    Row(
                      children: <Widget>[
                        IconButton(
                          key: const Key('char_editor_back'),
                          tooltip: '返回',
                          constraints: const BoxConstraints(
                            minWidth: DuskSpacing.minTouchTarget,
                            minHeight: DuskSpacing.minTouchTarget,
                          ),
                          onPressed: _handleBack,
                          icon: Icon(
                            Icons.arrow_back_rounded,
                            color: colors.textPrimary,
                          ),
                        ),
                        const SizedBox(width: DuskSpacing.space2),
                        Expanded(
                          child: Text(
                            widget.isCreating ? '新建角色卡' : '编辑角色卡',
                            style: DuskTypography.title(colors.textPrimary),
                          ),
                        ),
                        DuskPillButton(
                          key: const Key('char_editor_save_button'),
                          label: '保存',
                          icon: Icons.check_rounded,
                          isLoading: _isSaving,
                          onPressed: _saveCharacter,
                        ),
                      ],
                    ),
                    const SizedBox(height: DuskSpacing.space4),
                    SquircleCard(
                      borderRadius: DuskRadius.lg,
                      padding: const EdgeInsets.all(DuskSpacing.space5),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: <Widget>[
                          Text(
                            '基本信息',
                            style: DuskTypography.title(colors.textPrimary),
                          ),
                          const SizedBox(height: DuskSpacing.space4),
                          Row(
                            crossAxisAlignment: CrossAxisAlignment.center,
                            children: <Widget>[
                              ClipPath(
                                clipper: DuskRadius.clipper(
                                  DuskRadius.squircle(DuskRadius.md),
                                ),
                                child: SizedBox(
                                  width: 72,
                                  height: 84,
                                  child: CharacterAvatarView(
                                    name: previewName,
                                    avatarBlob: _avatarBlob,
                                  ),
                                ),
                              ),
                              const SizedBox(width: DuskSpacing.space4),
                              Expanded(
                                child: Wrap(
                                  spacing: DuskSpacing.space2,
                                  runSpacing: DuskSpacing.space2,
                                  children: <Widget>[
                                    DuskPillButton(
                                      key: const Key(
                                        'char_editor_pick_avatar_button',
                                      ),
                                      label:
                                          _avatarBlob == null ? '选择头像' : '更换头像',
                                      icon: Icons.image_outlined,
                                      variant: DuskPillButtonVariant.secondary,
                                      isLoading: _isUploadingAvatar,
                                      onPressed: _pickAvatar,
                                    ),
                                    if (_avatarBlob != null)
                                      DuskPillButton(
                                        key: const Key(
                                          'char_editor_clear_avatar_button',
                                        ),
                                        label: '清除',
                                        variant: DuskPillButtonVariant.subtle,
                                        onPressed: () {
                                          setState(() {
                                            _avatarBlob = null;
                                            _dirty = true;
                                          });
                                        },
                                      ),
                                  ],
                                ),
                              ),
                            ],
                          ),
                          const SizedBox(height: DuskSpacing.space4),
                          TextField(
                            key: const Key('char_editor_name_field'),
                            controller: _nameController,
                            onChanged: (_) {
                              setState(() {
                                _nameError = null;
                                _dirty = true;
                              });
                            },
                            style: DuskTypography.bodyCompact(
                              colors.textPrimary,
                            ),
                            decoration: _fieldDecoration(
                              colors,
                              '角色名称（必填）',
                              hintText: '例如：艾琳 / 星野',
                              errorText: _nameError,
                            ),
                          ),
                          const SizedBox(height: DuskSpacing.space3),
                          TextField(
                            key: const Key('char_editor_nickname_field'),
                            controller: _nicknameController,
                            onChanged: (_) => _markDirty(),
                            style: DuskTypography.bodyCompact(
                              colors.textPrimary,
                            ),
                            decoration: _fieldDecoration(
                              colors,
                              '昵称（可选）',
                              hintText: '对话中常用的简短称呼',
                            ),
                          ),
                          const SizedBox(height: DuskSpacing.space3),
                          TextField(
                            key: const Key('char_editor_tags_field'),
                            controller: _tagsController,
                            onChanged: (_) => _markDirty(),
                            style: DuskTypography.bodyCompact(
                              colors.textPrimary,
                            ),
                            decoration: _fieldDecoration(
                              colors,
                              '标签（用逗号分隔，可选）',
                              hintText: '例如：奇幻, 治愈, 原创',
                            ),
                          ),
                        ],
                      ),
                    ),
                    const SizedBox(height: DuskSpacing.space4),
                    SquircleCard(
                      borderRadius: DuskRadius.lg,
                      padding: const EdgeInsets.all(DuskSpacing.space5),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: <Widget>[
                          Text(
                            '核心人设',
                            style: DuskTypography.title(colors.textPrimary),
                          ),
                          const SizedBox(height: DuskSpacing.space4),
                          TextField(
                            key: const Key('char_editor_description_field'),
                            controller: _descriptionController,
                            minLines: 3,
                            maxLines: 8,
                            onChanged: (_) => _markDirty(),
                            style: DuskTypography.bodyCompact(
                              colors.textPrimary,
                            ),
                            decoration: _fieldDecoration(
                              colors,
                              '角色描述',
                              hintText: '外貌、身世、习惯、说话风格等核心设定',
                            ),
                          ),
                          const SizedBox(height: DuskSpacing.space3),
                          TextField(
                            key: const Key('char_editor_personality_field'),
                            controller: _personalityController,
                            minLines: 2,
                            maxLines: 5,
                            onChanged: (_) => _markDirty(),
                            style: DuskTypography.bodyCompact(
                              colors.textPrimary,
                            ),
                            decoration: _fieldDecoration(
                              colors,
                              '性格特征',
                              hintText: '例如：温和沉稳、带一点俏皮的观察力',
                            ),
                          ),
                          const SizedBox(height: DuskSpacing.space3),
                          TextField(
                            key: const Key('char_editor_scenario_field'),
                            controller: _scenarioController,
                            minLines: 2,
                            maxLines: 5,
                            onChanged: (_) => _markDirty(),
                            style: DuskTypography.bodyCompact(
                              colors.textPrimary,
                            ),
                            decoration: _fieldDecoration(
                              colors,
                              '背景场景',
                              hintText: '故事发生的地点、时间与当前局势',
                            ),
                          ),
                          const SizedBox(height: DuskSpacing.space3),
                          TextField(
                            key: const Key('char_editor_first_mes_field'),
                            controller: _firstMesController,
                            minLines: 3,
                            maxLines: 8,
                            onChanged: (_) => _markDirty(),
                            style: DuskTypography.bodyCompact(
                              colors.textPrimary,
                            ),
                            decoration: _fieldDecoration(
                              colors,
                              '开场白',
                              hintText: '新对话开始时角色发出的第一句话',
                            ),
                          ),
                        ],
                      ),
                    ),
                    const SizedBox(height: DuskSpacing.space4),
                    SquircleCard(
                      borderRadius: DuskRadius.lg,
                      padding: const EdgeInsets.all(DuskSpacing.space5),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: <Widget>[
                          Row(
                            children: <Widget>[
                              Expanded(
                                child: Column(
                                  crossAxisAlignment: CrossAxisAlignment.start,
                                  children: <Widget>[
                                    Text(
                                      '文本替换规则（正则脚本）',
                                      style: DuskTypography.title(
                                        colors.textPrimary,
                                      ),
                                    ),
                                    Text(
                                      '对用户输入、AI 回复或世界书内容做自动替换。',
                                      style: DuskTypography.caption(
                                        colors.textSecondary,
                                      ),
                                    ),
                                  ],
                                ),
                              ),
                              DuskPillButton(
                                key: const Key('char_editor_add_regex_button'),
                                label: '新增规则',
                                icon: Icons.add_rounded,
                                variant: DuskPillButtonVariant.subtle,
                                onPressed: () => _openRegexEditor(),
                              ),
                            ],
                          ),
                          const SizedBox(height: DuskSpacing.space3),
                          if (_regexScripts.isEmpty)
                            Text(
                              '还没有规则。点击「新增规则」添加第一条。',
                              style: DuskTypography.bodyCompact(
                                colors.textMuted,
                              ),
                            )
                          else
                            for (
                              var i = 0;
                              i < _regexScripts.length;
                              i++
                            ) ...<Widget>[
                              _RegexScriptRow(
                                index: i,
                                script: _regexScripts[i],
                                onToggle: (v) => _toggleRegexEnabled(i, v),
                                onEdit: () => _openRegexEditor(index: i),
                                onDelete: () => _deleteRegexScript(i),
                              ),
                              const SizedBox(height: DuskSpacing.space2),
                            ],
                        ],
                      ),
                    ),
                    const SizedBox(height: DuskSpacing.space4),
                    SquircleCard(
                      borderRadius: DuskRadius.lg,
                      padding: const EdgeInsets.all(DuskSpacing.space5),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: <Widget>[
                          InkWell(
                            key: const Key('char_editor_advanced_toggle'),
                            onTap:
                                () => setState(
                                  () => _showAdvanced = !_showAdvanced,
                                ),
                            child: Row(
                              children: <Widget>[
                                Expanded(
                                  child: Column(
                                    crossAxisAlignment:
                                        CrossAxisAlignment.start,
                                    children: <Widget>[
                                      Text(
                                        '进阶设定',
                                        style: DuskTypography.title(
                                          colors.textPrimary,
                                        ),
                                      ),
                                      Text(
                                        '备选开场白、对话示例、专属提示词与作者信息。',
                                        style: DuskTypography.caption(
                                          colors.textSecondary,
                                        ),
                                      ),
                                    ],
                                  ),
                                ),
                                Icon(
                                  _showAdvanced
                                      ? Icons.keyboard_arrow_up_rounded
                                      : Icons.keyboard_arrow_down_rounded,
                                  color: colors.textSecondary,
                                ),
                              ],
                            ),
                          ),
                          if (_showAdvanced) ...<Widget>[
                            const SizedBox(height: DuskSpacing.space4),
                            Row(
                              children: <Widget>[
                                Expanded(
                                  child: Text(
                                    '备选开场白（${_altGreetingControllers.length}）',
                                    style: DuskTypography.subtitle(
                                      colors.textPrimary,
                                    ),
                                  ),
                                ),
                                DuskPillButton(
                                  key: const Key(
                                    'char_editor_add_alt_greeting',
                                  ),
                                  label: '添加一条',
                                  icon: Icons.add_rounded,
                                  variant: DuskPillButtonVariant.subtle,
                                  onPressed: () {
                                    setState(() {
                                      _altGreetingControllers.add(
                                        TextEditingController(),
                                      );
                                      _dirty = true;
                                    });
                                  },
                                ),
                              ],
                            ),
                            for (
                              var i = 0;
                              i < _altGreetingControllers.length;
                              i++
                            ) ...<Widget>[
                              const SizedBox(height: DuskSpacing.space2),
                              Row(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: <Widget>[
                                  Expanded(
                                    child: TextField(
                                      key: Key('char_editor_alt_greeting_$i'),
                                      controller: _altGreetingControllers[i],
                                      minLines: 2,
                                      maxLines: 5,
                                      onChanged: (_) => _markDirty(),
                                      style: DuskTypography.bodyCompact(
                                        colors.textPrimary,
                                      ),
                                      decoration: _fieldDecoration(
                                        colors,
                                        '备选开场白 #${i + 1}',
                                      ),
                                    ),
                                  ),
                                  IconButton(
                                    tooltip: '移除该开场白',
                                    constraints: const BoxConstraints(
                                      minWidth: DuskSpacing.minTouchTarget,
                                      minHeight: DuskSpacing.minTouchTarget,
                                    ),
                                    onPressed: () {
                                      setState(() {
                                        final removed = _altGreetingControllers
                                            .removeAt(i);
                                        removed.dispose();
                                        _dirty = true;
                                      });
                                    },
                                    icon: Icon(
                                      Icons.delete_outline_rounded,
                                      color: colors.semanticDanger,
                                    ),
                                  ),
                                ],
                              ),
                            ],
                            const SizedBox(height: DuskSpacing.space3),
                            TextField(
                              key: const Key('char_editor_mes_example_field'),
                              controller: _mesExampleController,
                              minLines: 3,
                              maxLines: 6,
                              onChanged: (_) => _markDirty(),
                              style: DuskTypography.bodyCompact(
                                colors.textPrimary,
                              ),
                              decoration: _fieldDecoration(
                                colors,
                                '对话示例',
                                hintText: '用于示范角色的语气与回复格式',
                              ),
                            ),
                            const SizedBox(height: DuskSpacing.space3),
                            TextField(
                              key: const Key('char_editor_system_prompt_field'),
                              controller: _systemPromptController,
                              minLines: 2,
                              maxLines: 5,
                              onChanged: (_) => _markDirty(),
                              style: DuskTypography.bodyCompact(
                                colors.textPrimary,
                              ),
                              decoration: _fieldDecoration(
                                colors,
                                '专属系统提示词',
                                hintText: '仅对该角色生效的额外指令',
                              ),
                            ),
                            const SizedBox(height: DuskSpacing.space3),
                            TextField(
                              key: const Key('char_editor_post_history_field'),
                              controller: _postHistoryController,
                              minLines: 2,
                              maxLines: 4,
                              onChanged: (_) => _markDirty(),
                              style: DuskTypography.bodyCompact(
                                colors.textPrimary,
                              ),
                              decoration: _fieldDecoration(
                                colors,
                                '对话后置指令',
                                hintText: '放在聊天历史末尾的提醒指令',
                              ),
                            ),
                            const SizedBox(height: DuskSpacing.space3),
                            Row(
                              children: <Widget>[
                                Expanded(
                                  child: TextField(
                                    key: const Key('char_editor_creator_field'),
                                    controller: _creatorController,
                                    onChanged: (_) => _markDirty(),
                                    style: DuskTypography.bodyCompact(
                                      colors.textPrimary,
                                    ),
                                    decoration: _fieldDecoration(colors, '创作者'),
                                  ),
                                ),
                                const SizedBox(width: DuskSpacing.space3),
                                Expanded(
                                  child: TextField(
                                    key: const Key('char_editor_version_field'),
                                    controller: _versionController,
                                    onChanged: (_) => _markDirty(),
                                    style: DuskTypography.bodyCompact(
                                      colors.textPrimary,
                                    ),
                                    decoration: _fieldDecoration(
                                      colors,
                                      '版本号',
                                      hintText: '1.0',
                                    ),
                                  ),
                                ),
                              ],
                            ),
                            const SizedBox(height: DuskSpacing.space3),
                            TextField(
                              key: const Key('char_editor_creator_notes_field'),
                              controller: _creatorNotesController,
                              minLines: 2,
                              maxLines: 4,
                              onChanged: (_) => _markDirty(),
                              style: DuskTypography.bodyCompact(
                                colors.textPrimary,
                              ),
                              decoration: _fieldDecoration(colors, '创作者备注'),
                            ),
                          ],
                        ],
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _RegexScriptRow extends StatelessWidget {
  const _RegexScriptRow({
    required this.index,
    required this.script,
    required this.onToggle,
    required this.onEdit,
    required this.onDelete,
  });

  final int index;
  final RegexScriptDto script;
  final ValueChanged<bool> onToggle;
  final VoidCallback onEdit;
  final VoidCallback onDelete;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final title =
        script.scriptName.trim().isEmpty ? '未命名规则' : script.scriptName.trim();

    return Container(
      key: Key('char_editor_regex_row_$index'),
      padding: const EdgeInsets.all(DuskSpacing.space3),
      decoration: ShapeDecoration(
        color: colors.surfaceElevated2,
        shape: DuskRadius.squircle(
          DuskRadius.sm,
          side: BorderSide(color: colors.borderSubtle),
        ),
      ),
      child: Row(
        children: <Widget>[
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(
                  title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: DuskTypography.subtitle(colors.textPrimary),
                ),
                const SizedBox(height: 2),
                Text(
                  _regexScriptSummary(script),
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: DuskTypography.caption(colors.textSecondary),
                ),
              ],
            ),
          ),
          Switch(
            key: Key('char_editor_regex_toggle_$index'),
            value: !script.disabled,
            onChanged: onToggle,
          ),
          IconButton(
            key: Key('char_editor_regex_edit_$index'),
            tooltip: '编辑规则',
            constraints: const BoxConstraints(
              minWidth: DuskSpacing.minTouchTarget,
              minHeight: DuskSpacing.minTouchTarget,
            ),
            onPressed: onEdit,
            icon: Icon(Icons.edit_outlined, color: colors.textSecondary),
          ),
          IconButton(
            key: Key('char_editor_regex_delete_$index'),
            tooltip: '删除规则',
            constraints: const BoxConstraints(
              minWidth: DuskSpacing.minTouchTarget,
              minHeight: DuskSpacing.minTouchTarget,
            ),
            onPressed: onDelete,
            icon: Icon(
              Icons.delete_outline_rounded,
              color: colors.semanticDanger,
            ),
          ),
        ],
      ),
    );
  }
}

String _regexScriptSummary(RegexScriptDto script) {
  final scopes = <String>[
    for (final placement in script.placement) _regexPlacementLabel(placement),
  ];
  final scopeText = scopes.isEmpty ? '未选择作用范围' : scopes.join('、');
  final track =
      script.displayOnly
          ? '仅界面展示'
          : script.promptOnly
          ? '仅发送给模型'
          : '同时生效';
  return '$scopeText · $track';
}

String _regexPlacementLabel(RegexPlacementDto placement) {
  return switch (placement) {
    RegexPlacementDto.userInput => '用户输入',
    RegexPlacementDto.aiOutput => 'AI 回复',
    RegexPlacementDto.worldInfo => '世界书',
  };
}
