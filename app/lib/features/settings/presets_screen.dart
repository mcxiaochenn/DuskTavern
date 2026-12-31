import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_option_pill.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/features/settings/widgets/regex_script_editor_sheet.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

const int _kMaxU32 = 0xFFFFFFFF;
const int _kMaxCustomBlockNameLength = 64;

/// Model sampling & system prompt Preset management screen (`/settings/presets`).
class PresetsScreen extends ConsumerStatefulWidget {
  const PresetsScreen({super.key});

  @override
  ConsumerState<PresetsScreen> createState() => _PresetsScreenState();
}

class _PresetsScreenState extends ConsumerState<PresetsScreen> {
  bool _isImporting = false;
  String? _exportingPresetId;

  Future<void> _openPresetEditor({PresetDto? existing}) async {
    final currentState = switch (ref.read(presetListProvider)) {
      AsyncData(:final value) => value,
      _ => const PresetListState(presets: <PresetDto>[]),
    };
    final isCurrentlyDefault =
        existing != null && existing.id == currentState.defaultPresetId;
    final defaultWhenNew = existing == null && currentState.presets.isEmpty;

    final result = await showDialog<_PresetEditorResult>(
      context: context,
      builder:
          (dialogContext) => _PresetEditorDialog(
            initial: existing,
            initialSetAsDefault: isCurrentlyDefault || defaultWhenNew,
          ),
    );
    if (result == null || !mounted) {
      return;
    }
    try {
      final saved = await ref
          .read(presetListProvider.notifier)
          .savePreset(result.dto, setAsDefault: result.setAsDefault);
      if (!result.setAsDefault && isCurrentlyDefault) {
        await ref.read(presetListProvider.notifier).setDefaultPreset(null);
      }
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('已保存预设「${saved.name}」')));
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('保存预设失败：${_formatError(error)}')));
    }
  }

  Future<void> _openPromptManager(PresetDto preset) async {
    final colors = DuskThemeColors.of(context);
    // A confirmation toast from the previous save is hosted by a Scaffold that
    // sits above this sheet, so it would cover the sheet's 保存 / 取消 bar and
    // swallow taps on it.
    ScaffoldMessenger.of(context).clearSnackBars();
    final updated = await showModalBottomSheet<PresetDto>(
      context: context,
      isScrollControlled: true,
      useSafeArea: true,
      backgroundColor: colors.surfaceElevated1,
      shape: DuskRadius.squircleTop(
        DuskRadius.lg,
        side: BorderSide(color: colors.borderStrong),
      ),
      builder: (sheetContext) => _PromptManagerSheet(initial: preset),
    );
    if (updated == null || !mounted) {
      return;
    }
    try {
      final saved = await ref
          .read(presetListProvider.notifier)
          .savePreset(updated);
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('已保存预设「${saved.name}」')));
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('保存预设失败：${_formatError(error)}')));
    }
  }

  Future<void> _toggleDefault(PresetDto preset, bool isDefault) async {
    try {
      await ref
          .read(presetListProvider.notifier)
          .setDefaultPreset(isDefault ? null : preset.id);
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text('切换默认预设失败：${_formatError(error)}')),
      );
    }
  }

  Future<void> _importExternalPreset() async {
    if (_isImporting) {
      return;
    }
    setState(() => _isImporting = true);
    try {
      final picked =
          await ref.read(presetFileTransferProvider).pickPresetJson();
      if (picked == null || !mounted) {
        return;
      }
      final result = await ref
          .read(presetListProvider.notifier)
          .importExternalPreset(
            jsonStr: picked.jsonText,
            fallbackName: _fallbackPresetName(picked.filename),
          );
      if (!mounted) {
        return;
      }
      _recordImportDiagnostics(result);
      // Stop the inline spinner before opening the notice dialog so the button
      // does not keep animating underneath the modal.
      setState(() => _isImporting = false);
      if (result.scrubbedSecretKeys.isNotEmpty || result.warnings.isNotEmpty) {
        await _showImportNoticeDialog(result);
        if (!mounted) {
          return;
        }
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('已导入预设「${result.preset.name}」')));
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('导入预设失败：${_formatError(error)}')));
    } finally {
      if (mounted) {
        setState(() => _isImporting = false);
      }
    }
  }

  Future<void> _exportExternalPreset(PresetDto preset) async {
    if (_exportingPresetId != null) {
      return;
    }
    setState(() => _exportingPresetId = preset.id);
    try {
      final jsonText = await ref
          .read(presetListProvider.notifier)
          .exportExternalPreset(preset.id);
      if (!mounted) {
        return;
      }
      final sanitized = preset.name.trim().replaceAll(
        RegExp(r'[\\/:*?"<>|]+'),
        '_',
      );
      final suggested = sanitized.isEmpty ? preset.id : sanitized;
      final outcome = await ref
          .read(presetFileTransferProvider)
          .exportPresetJson(
            suggestedFileName: '$suggested.json',
            jsonText: jsonText,
          );
      if (!mounted) {
        return;
      }
      switch (outcome) {
        case PresetExportOutcome.saved:
          ScaffoldMessenger.of(
            context,
          ).showSnackBar(const SnackBar(content: Text('预设 JSON 已保存到所选位置')));
        case PresetExportOutcome.shared:
          ScaffoldMessenger.of(
            context,
          ).showSnackBar(const SnackBar(content: Text('预设 JSON 已分享出去')));
        case PresetExportOutcome.cancelled:
          break;
      }
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('导出预设失败：${_formatError(error)}')));
    } finally {
      if (mounted) {
        setState(() => _exportingPresetId = null);
      }
    }
  }

  void _recordImportDiagnostics(ImportPresetResultDto result) {
    if (result.scrubbedSecretKeys.isEmpty && result.warnings.isEmpty) {
      return;
    }
    DuskDiagnosticLog.record(
      DuskDiagnosticEntry(
        timestamp: DateTime.now(),
        category: 'preset',
        action: 'import_external_preset',
        detail:
            'scrubbed=${result.scrubbedSecretKeys.join(',')} '
            'warnings=${result.warnings.length}',
        outcome: 'success',
      ),
    );
  }

  Future<void> _showImportNoticeDialog(ImportPresetResultDto result) {
    final colors = DuskThemeColors.of(context);
    final scrubbedCount = result.scrubbedSecretKeys.length;
    final warningCount = result.warnings.length;
    return showDialog<void>(
      context: context,
      builder: (dialogContext) {
        return AlertDialog(
          key: const Key('preset_import_notice_dialog'),
          backgroundColor: colors.surfaceElevated1,
          shape: DuskRadius.squircle(
            DuskRadius.lg,
            side: BorderSide(color: colors.borderStrong),
          ),
          title: Text('导入完成', style: DuskTypography.title(colors.textPrimary)),
          content: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              Text(
                '已导入预设「${result.preset.name}」。',
                style: DuskTypography.bodyCompact(colors.textPrimary),
              ),
              if (scrubbedCount > 0) ...<Widget>[
                const SizedBox(height: DuskSpacing.space3),
                Text(
                  '为保护你的隐私，文件里的 $scrubbedCount 项敏感信息（例如密钥）已自动移除，不会保存到本机。',
                  style: DuskTypography.bodyCompact(colors.semanticWarning),
                ),
              ],
              if (warningCount > 0) ...<Widget>[
                const SizedBox(height: DuskSpacing.space2),
                Text(
                  '另有 $warningCount 条提示已记录在本地日志中。',
                  style: DuskTypography.caption(colors.textSecondary),
                ),
              ],
            ],
          ),
          actions: <Widget>[
            DuskPillButton(
              key: const Key('preset_import_notice_confirm_button'),
              label: '知道了',
              onPressed: () => Navigator.of(dialogContext).pop(),
            ),
          ],
        );
      },
    );
  }

  static String _fallbackPresetName(String filename) {
    final trimmed = filename.trim();
    if (trimmed.isEmpty) {
      return '导入的预设';
    }
    final dot = trimmed.lastIndexOf('.');
    final base = dot > 0 ? trimmed.substring(0, dot) : trimmed;
    return base.trim().isEmpty ? '导入的预设' : base.trim();
  }

  Future<void> _confirmDelete(PresetDto preset) async {
    final colors = DuskThemeColors.of(context);
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (dialogContext) {
        return AlertDialog(
          backgroundColor: colors.surfaceElevated1,
          shape: DuskRadius.squircle(
            DuskRadius.lg,
            side: BorderSide(color: colors.borderStrong),
          ),
          title: Text(
            '删除预设「${preset.name}」？',
            style: DuskTypography.title(colors.textPrimary),
          ),
          content: Text(
            '删除后，已绑定该预设的对话将恢复使用默认参数。',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          actions: <Widget>[
            DuskPillButton(
              label: '取消',
              variant: DuskPillButtonVariant.subtle,
              onPressed: () => Navigator.of(dialogContext).pop(false),
            ),
            DuskPillButton(
              key: const Key('preset_delete_confirm_button'),
              label: '删除',
              variant: DuskPillButtonVariant.danger,
              onPressed: () => Navigator.of(dialogContext).pop(true),
            ),
          ],
        );
      },
    );
    if (confirmed != true || !mounted) {
      return;
    }
    try {
      await ref.read(presetListProvider.notifier).removePreset(preset.id);
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('删除预设失败：${_formatError(error)}')));
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final presetsAsync = ref.watch(presetListProvider);
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

    return SafeArea(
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
                        key: const Key('presets_back_button'),
                        tooltip: '返回设置',
                        constraints: const BoxConstraints(
                          minWidth: DuskSpacing.minTouchTarget,
                          minHeight: DuskSpacing.minTouchTarget,
                        ),
                        onPressed: () => context.go(AppRoutes.settings),
                        icon: Icon(
                          Icons.arrow_back_rounded,
                          color: colors.textPrimary,
                        ),
                      ),
                      const SizedBox(width: DuskSpacing.space2),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: <Widget>[
                            Text(
                              '采样与提示词预设',
                              style: DuskTypography.display(colors.textPrimary),
                            ),
                            Text(
                              '调节回复风格、长度上限与通用提示词，新对话默认生效。',
                              style: DuskTypography.bodyCompact(
                                colors.textSecondary,
                              ),
                            ),
                          ],
                        ),
                      ),
                      const SizedBox(width: DuskSpacing.space2),
                      DuskPillButton(
                        key: const Key('presets_add_button'),
                        label: '新建预设',
                        icon: Icons.add_rounded,
                        onPressed: () => _openPresetEditor(),
                      ),
                    ],
                  ),
                  const SizedBox(height: DuskSpacing.space3),
                  Align(
                    alignment: Alignment.centerLeft,
                    child: DuskPillButton(
                      key: const Key('presets_import_json_button'),
                      label: '导入预设 JSON',
                      icon: Icons.file_download_outlined,
                      variant: DuskPillButtonVariant.secondary,
                      isLoading: _isImporting,
                      onPressed: _isImporting ? null : _importExternalPreset,
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  switch (presetsAsync) {
                    AsyncLoading() => const Padding(
                      padding: EdgeInsets.symmetric(
                        vertical: DuskSpacing.space8,
                      ),
                      child: Center(child: CircularProgressIndicator()),
                    ),
                    AsyncError(:final error) => SquircleCard(
                      borderRadius: DuskRadius.lg,
                      padding: const EdgeInsets.all(DuskSpacing.space5),
                      child: Column(
                        children: <Widget>[
                          Text(
                            '加载预设失败：${_formatError(error)}',
                            style: DuskTypography.bodyCompact(
                              colors.semanticDanger,
                            ),
                          ),
                          const SizedBox(height: DuskSpacing.space3),
                          DuskPillButton(
                            key: const Key('presets_retry_button'),
                            label: '重试',
                            onPressed:
                                () =>
                                    ref
                                        .read(presetListProvider.notifier)
                                        .refresh(),
                          ),
                        ],
                      ),
                    ),
                    AsyncData(:final value) when value.presets.isEmpty =>
                      SquircleCard(
                        key: const Key('presets_empty_card'),
                        borderRadius: DuskRadius.lg,
                        padding: const EdgeInsets.all(DuskSpacing.space6),
                        child: Column(
                          children: <Widget>[
                            Icon(
                              Icons.tune_rounded,
                              size: 40,
                              color: colors.brandPrimary,
                            ),
                            const SizedBox(height: DuskSpacing.space3),
                            Text(
                              '尚未创建自定义预设',
                              style: DuskTypography.title(colors.textPrimary),
                            ),
                            const SizedBox(height: DuskSpacing.space2),
                            Text(
                              '还没有自定义预设，当前将使用默认参数。新建预设可按喜好调节回复风格与长度。',
                              textAlign: TextAlign.center,
                              style: DuskTypography.bodyCompact(
                                colors.textSecondary,
                              ),
                            ),
                            const SizedBox(height: DuskSpacing.space4),
                            DuskPillButton(
                              key: const Key('presets_empty_add_button'),
                              label: '创建首个预设',
                              icon: Icons.add_rounded,
                              onPressed: () => _openPresetEditor(),
                            ),
                          ],
                        ),
                      ),
                    AsyncData(:final value) => Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: <Widget>[
                        for (final preset in value.presets) ...<Widget>[
                          _PresetCard(
                            preset: preset,
                            isDefault: preset.id == value.defaultPresetId,
                            isExporting: _exportingPresetId == preset.id,
                            onEdit: () => _openPresetEditor(existing: preset),
                            onPromptManager: () => _openPromptManager(preset),
                            onToggleDefault:
                                () => _toggleDefault(
                                  preset,
                                  preset.id == value.defaultPresetId,
                                ),
                            onDelete: () => _confirmDelete(preset),
                            onExport: () => _exportExternalPreset(preset),
                          ),
                          const SizedBox(height: DuskSpacing.space3),
                        ],
                      ],
                    ),
                  },
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _PresetCard extends StatelessWidget {
  const _PresetCard({
    required this.preset,
    required this.isDefault,
    required this.isExporting,
    required this.onEdit,
    required this.onPromptManager,
    required this.onToggleDefault,
    required this.onDelete,
    required this.onExport,
  });

  final PresetDto preset;
  final bool isDefault;
  final bool isExporting;
  final VoidCallback onEdit;
  final VoidCallback onPromptManager;
  final VoidCallback onToggleDefault;
  final VoidCallback onDelete;
  final VoidCallback onExport;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final mainSystem = extractMainSystemPrompt(preset).trim();
    final sampling = preset.sampling;

    final metrics = <String>[
      '上下文 ${preset.maxContextTokens}',
      '回复 ${preset.maxResponseTokens}',
      if (sampling.temperature != null)
        'Temp ${_formatNum(sampling.temperature!)}',
      if (sampling.topP != null) 'Top-P ${_formatNum(sampling.topP!)}',
      if (sampling.topK != null) 'Top-K ${sampling.topK}',
    ];

    return SquircleCard(
      key: Key('preset_card_${preset.id}'),
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space4),
      borderColor: isDefault ? colors.brandPrimary : colors.borderSubtle,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Row(
            children: <Widget>[
              Expanded(
                child: Wrap(
                  spacing: DuskSpacing.space2,
                  runSpacing: DuskSpacing.space1,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: <Widget>[
                    Text(
                      preset.name,
                      style: DuskTypography.title(colors.textPrimary),
                    ),
                    if (isDefault)
                      Container(
                        key: Key('preset_default_badge_${preset.id}'),
                        padding: const EdgeInsets.symmetric(
                          horizontal: DuskSpacing.space2,
                          vertical: 2,
                        ),
                        decoration: ShapeDecoration(
                          color: colors.brandTintSubtle,
                          shape: DuskRadius.pillShape(
                            side: BorderSide(color: colors.brandPrimary),
                          ),
                        ),
                        child: Text(
                          '默认',
                          style: DuskTypography.caption(colors.brandPrimary),
                        ),
                      ),
                  ],
                ),
              ),
              IconButton(
                key: Key('preset_edit_${preset.id}'),
                tooltip: '编辑预设',
                constraints: const BoxConstraints(
                  minWidth: DuskSpacing.minTouchTarget,
                  minHeight: DuskSpacing.minTouchTarget,
                ),
                onPressed: onEdit,
                icon: Icon(
                  Icons.edit_outlined,
                  size: 20,
                  color: colors.textSecondary,
                ),
              ),
              IconButton(
                key: Key('preset_delete_${preset.id}'),
                tooltip: '删除预设',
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
          const SizedBox(height: DuskSpacing.space2),
          Text(
            metrics.join(' · '),
            style: DuskTypography.mono(colors.textSecondary),
          ),
          if (mainSystem.isNotEmpty) ...<Widget>[
            const SizedBox(height: DuskSpacing.space2),
            Text(
              mainSystem,
              maxLines: 3,
              overflow: TextOverflow.ellipsis,
              style: DuskTypography.bodyCompact(colors.textSecondary),
            ),
          ],
          const SizedBox(height: DuskSpacing.space3),
          Wrap(
            spacing: DuskSpacing.space2,
            runSpacing: DuskSpacing.space2,
            children: <Widget>[
              DuskPillButton(
                key: Key('preset_set_default_${preset.id}'),
                label: isDefault ? '取消默认' : '设为新对话默认',
                icon:
                    isDefault ? Icons.star_rounded : Icons.star_outline_rounded,
                variant:
                    isDefault
                        ? DuskPillButtonVariant.subtle
                        : DuskPillButtonVariant.secondary,
                onPressed: onToggleDefault,
              ),
              DuskPillButton(
                key: Key('preset_prompt_manager_${preset.id}'),
                label: '编排提示词',
                icon: Icons.reorder_rounded,
                variant: DuskPillButtonVariant.secondary,
                onPressed: onPromptManager,
              ),
              DuskPillButton(
                key: Key('preset_export_json_${preset.id}'),
                label: '导出预设 JSON',
                icon: Icons.file_upload_outlined,
                variant: DuskPillButtonVariant.secondary,
                isLoading: isExporting,
                onPressed: isExporting ? null : onExport,
              ),
            ],
          ),
        ],
      ),
    );
  }

  static String _formatNum(double value) {
    final fixed = value.toStringAsFixed(2);
    return fixed
        .replaceFirst(RegExp(r'0+$'), '')
        .replaceFirst(RegExp(r'\.$'), '');
  }
}

class _PresetEditorResult {
  const _PresetEditorResult({required this.dto, required this.setAsDefault});

  final PresetDto dto;
  final bool setAsDefault;
}

class _CustomPromptBlockResult {
  const _CustomPromptBlockResult({
    required this.id,
    required this.role,
    required this.content,
  });

  final String id;
  final MessageRoleDto role;
  final String content;
}

class _PresetEditorDialog extends StatefulWidget {
  const _PresetEditorDialog({this.initial, required this.initialSetAsDefault});

  final PresetDto? initial;
  final bool initialSetAsDefault;

  @override
  State<_PresetEditorDialog> createState() => _PresetEditorDialogState();
}

class _PresetEditorDialogState extends State<_PresetEditorDialog> {
  late final TextEditingController _nameController;
  late final TextEditingController _mainSystemController;
  late final TextEditingController _maxContextController;
  late final TextEditingController _maxResponseController;
  late final TextEditingController _temperatureController;
  late final TextEditingController _topPController;
  late final TextEditingController _topKController;
  late final TextEditingController _freqPenaltyController;
  late final TextEditingController _presPenaltyController;
  late final TextEditingController _stopsController;
  late final TextEditingController _budgetTokensController;
  late final TextEditingController _maxHistoryController;
  late ReasoningModeDto _reasoningMode;
  ReasoningEffortDto? _reasoningEffort;
  late ReasoningDialectDto _reasoningDialect;
  late bool _showReasoning;
  late bool _autoContextFromCatalog;
  late bool _includeReasoningInHistory;
  late bool _setAsDefault;
  String? _validationError;

  @override
  void initState() {
    super.initState();
    final init = widget.initial;
    final sampling = init?.sampling;
    final reasoning = init?.reasoning;
    final ctx = init?.context;
    _nameController = TextEditingController(text: init?.name ?? '');
    _mainSystemController = TextEditingController(
      text: init == null ? '' : extractMainSystemPrompt(init),
    );
    _maxContextController = TextEditingController(
      text: (init?.maxContextTokens ?? 32768).toString(),
    );
    _maxResponseController = TextEditingController(
      text: (init?.maxResponseTokens ?? 1024).toString(),
    );
    final isNew = init == null;
    _temperatureController = TextEditingController(
      text: isNew ? '0.85' : (sampling?.temperature?.toString() ?? ''),
    );
    _topPController = TextEditingController(
      text: isNew ? '0.95' : (sampling?.topP?.toString() ?? ''),
    );
    _topKController = TextEditingController(
      text: sampling?.topK?.toString() ?? '',
    );
    _freqPenaltyController = TextEditingController(
      text: isNew ? '0.0' : (sampling?.frequencyPenalty?.toString() ?? ''),
    );
    _presPenaltyController = TextEditingController(
      text: isNew ? '0.0' : (sampling?.presencePenalty?.toString() ?? ''),
    );
    _stopsController = TextEditingController(
      text: (sampling?.stopSequences ?? const <String>[]).join('\n'),
    );
    _budgetTokensController = TextEditingController(
      text: reasoning?.budgetTokens?.toString() ?? '',
    );
    _maxHistoryController = TextEditingController(
      text: ctx?.maxHistoryMessages?.toString() ?? '',
    );
    _reasoningMode = reasoning?.mode ?? ReasoningModeDto.auto;
    _reasoningEffort = reasoning?.effort;
    _reasoningDialect = reasoning?.dialect ?? ReasoningDialectDto.auto;
    _showReasoning = reasoning?.showReasoning ?? true;
    _autoContextFromCatalog = ctx?.autoContextFromCatalog ?? true;
    _includeReasoningInHistory = ctx?.includeReasoningInHistory ?? false;
    _setAsDefault = widget.initialSetAsDefault;
  }

  @override
  void dispose() {
    _nameController.dispose();
    _mainSystemController.dispose();
    _maxContextController.dispose();
    _maxResponseController.dispose();
    _temperatureController.dispose();
    _topPController.dispose();
    _topKController.dispose();
    _freqPenaltyController.dispose();
    _presPenaltyController.dispose();
    _stopsController.dispose();
    _budgetTokensController.dispose();
    _maxHistoryController.dispose();
    super.dispose();
  }

  double? _parseOptionalFiniteDouble(
    String raw,
    String label,
    List<String> errors,
  ) {
    final trimmed = raw.trim();
    if (trimmed.isEmpty) {
      return null;
    }
    final parsed = double.tryParse(trimmed);
    if (parsed == null || !parsed.isFinite) {
      errors.add('$label 必须是有效数字');
      return null;
    }
    return parsed;
  }

  int? _parseOptionalU32(String raw, String label, List<String> errors) {
    final trimmed = raw.trim();
    if (trimmed.isEmpty) {
      return null;
    }
    final parsed = int.tryParse(trimmed);
    if (parsed == null || parsed < 0 || parsed > _kMaxU32) {
      errors.add('$label 必须为 0–$_kMaxU32 之间的整数');
      return null;
    }
    return parsed;
  }

  void _submit() {
    final errors = <String>[];
    final name = _nameController.text.trim();
    if (name.isEmpty) {
      errors.add('预设名称不能为空');
    }

    final maxContext = int.tryParse(_maxContextController.text.trim());
    final maxResponse = int.tryParse(_maxResponseController.text.trim());
    if (maxContext == null || maxContext <= 0 || maxContext > _kMaxU32) {
      errors.add('最大上下文 Token 必须为正整数');
    }
    if (maxResponse == null || maxResponse <= 0 || maxResponse > _kMaxU32) {
      errors.add('最大回复 Token 必须为正整数');
    }
    if (maxContext != null &&
        maxResponse != null &&
        maxResponse >= maxContext) {
      errors.add('最大回复 Token 必须小于最大上下文 Token');
    }

    final temperature = _parseOptionalFiniteDouble(
      _temperatureController.text,
      'Temperature',
      errors,
    );
    final topP = _parseOptionalFiniteDouble(
      _topPController.text,
      'Top-P',
      errors,
    );
    final topK = _parseOptionalU32(_topKController.text, 'Top-K', errors);
    final budgetTokens = _parseOptionalU32(
      _budgetTokensController.text,
      '思考预算 Tokens',
      errors,
    );
    final maxHistoryMessages = _parseOptionalU32(
      _maxHistoryController.text,
      '最大历史消息数',
      errors,
    );
    final freqPenalty = _parseOptionalFiniteDouble(
      _freqPenaltyController.text,
      'Frequency Penalty',
      errors,
    );
    final presPenalty = _parseOptionalFiniteDouble(
      _presPenaltyController.text,
      'Presence Penalty',
      errors,
    );

    if (errors.isNotEmpty) {
      setState(() => _validationError = errors.first);
      return;
    }

    final stops =
        _stopsController.text
            .split('\n')
            .map((line) => line.trim())
            .where((line) => line.isNotEmpty)
            .toList();

    final init = widget.initial;
    final nextPromptOrder = applyMainSystemPrompt(
      init?.promptOrder ?? const <PromptOrderItemDto>[],
      _mainSystemController.text,
    );

    final dto = PresetDto(
      id: init?.id ?? '',
      name: name,
      providerProfileRef: init?.providerProfileRef ?? '',
      modelId: init?.modelId ?? '',
      maxContextTokens: maxContext!,
      maxResponseTokens: maxResponse!,
      sampling: SamplingParamsDto(
        temperature: temperature,
        topP: topP,
        topK: topK,
        minP: init?.sampling.minP,
        frequencyPenalty: freqPenalty,
        presencePenalty: presPenalty,
        repetitionPenalty: init?.sampling.repetitionPenalty,
        stopSequences: stops,
      ),
      promptOrder: nextPromptOrder,
      reasoning: ReasoningParamsDto(
        mode: _reasoningMode,
        effort: _reasoningEffort,
        budgetTokens: budgetTokens,
        dialect: _reasoningDialect,
        showReasoning: _showReasoning,
      ),
      context: ContextParamsDto(
        maxHistoryMessages: maxHistoryMessages,
        includeReasoningInHistory: _includeReasoningInHistory,
        autoContextFromCatalog: _autoContextFromCatalog,
      ),
      regexScripts: init?.regexScripts ?? const <RegexScriptDto>[],
      extensionsJson: init?.extensionsJson ?? '{}',
      updatedAt: init?.updatedAt ?? '',
    );

    Navigator.of(
      context,
    ).pop(_PresetEditorResult(dto: dto, setAsDefault: _setAsDefault));
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return AlertDialog(
      key: const Key('preset_editor_dialog'),
      backgroundColor: colors.surfaceElevated1,
      scrollable: true,
      shape: DuskRadius.squircle(
        DuskRadius.lg,
        side: BorderSide(color: colors.borderStrong),
      ),
      title: Text(
        widget.initial == null ? '新建预设' : '编辑预设',
        style: DuskTypography.title(colors.textPrimary),
      ),
      content: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 460),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            TextField(
              key: const Key('preset_name_input'),
              controller: _nameController,
              decoration: const InputDecoration(
                labelText: '预设名称',
                hintText: '例如：暮光叙事 / 稳定低温度',
              ),
            ),
            const SizedBox(height: DuskSpacing.space3),
            TextField(
              key: const Key('preset_main_system_input'),
              controller: _mainSystemController,
              minLines: 3,
              maxLines: 6,
              decoration: const InputDecoration(
                labelText: '全局系统提示词',
                hintText: '留空则仅使用角色自身设定',
                alignLabelWithHint: true,
              ),
            ),
            const SizedBox(height: DuskSpacing.space3),
            Row(
              children: <Widget>[
                Expanded(
                  child: TextField(
                    key: const Key('preset_max_context_input'),
                    controller: _maxContextController,
                    keyboardType: TextInputType.number,
                    decoration: const InputDecoration(
                      labelText: '最大上下文 Tokens',
                    ),
                  ),
                ),
                const SizedBox(width: DuskSpacing.space3),
                Expanded(
                  child: TextField(
                    key: const Key('preset_max_response_input'),
                    controller: _maxResponseController,
                    keyboardType: TextInputType.number,
                    decoration: const InputDecoration(labelText: '最大回复 Tokens'),
                  ),
                ),
              ],
            ),
            const SizedBox(height: DuskSpacing.space3),
            Row(
              children: <Widget>[
                Expanded(
                  child: TextField(
                    key: const Key('preset_temperature_input'),
                    controller: _temperatureController,
                    keyboardType: const TextInputType.numberWithOptions(
                      decimal: true,
                    ),
                    decoration: const InputDecoration(
                      labelText: 'Temperature',
                      hintText: '留空用默认',
                    ),
                  ),
                ),
                const SizedBox(width: DuskSpacing.space3),
                Expanded(
                  child: TextField(
                    key: const Key('preset_top_p_input'),
                    controller: _topPController,
                    keyboardType: const TextInputType.numberWithOptions(
                      decimal: true,
                    ),
                    decoration: const InputDecoration(
                      labelText: 'Top-P',
                      hintText: '留空用默认',
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: DuskSpacing.space3),
            TextField(
              key: const Key('preset_top_k_input'),
              controller: _topKController,
              keyboardType: TextInputType.number,
              decoration: const InputDecoration(
                labelText: 'Top-K（可选）',
                hintText: '留空交由模型端默认',
              ),
            ),
            const SizedBox(height: DuskSpacing.space3),
            Row(
              children: <Widget>[
                Expanded(
                  child: TextField(
                    key: const Key('preset_freq_penalty_input'),
                    controller: _freqPenaltyController,
                    keyboardType: const TextInputType.numberWithOptions(
                      decimal: true,
                      signed: true,
                    ),
                    decoration: const InputDecoration(
                      labelText: 'Frequency Penalty',
                    ),
                  ),
                ),
                const SizedBox(width: DuskSpacing.space3),
                Expanded(
                  child: TextField(
                    key: const Key('preset_pres_penalty_input'),
                    controller: _presPenaltyController,
                    keyboardType: const TextInputType.numberWithOptions(
                      decimal: true,
                      signed: true,
                    ),
                    decoration: const InputDecoration(
                      labelText: 'Presence Penalty',
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: DuskSpacing.space3),
            TextField(
              key: const Key('preset_stops_input'),
              controller: _stopsController,
              minLines: 1,
              maxLines: 3,
              decoration: const InputDecoration(
                labelText: '停止词（每行一条，可选）',
                alignLabelWithHint: true,
              ),
            ),
            const SizedBox(height: DuskSpacing.space4),
            Text('思考与上下文', style: DuskTypography.subtitle(colors.textPrimary)),
            const SizedBox(height: DuskSpacing.space2),
            DropdownButtonFormField<ReasoningModeDto>(
              key: const Key('preset_reasoning_mode_dropdown'),
              initialValue: _reasoningMode,
              decoration: const InputDecoration(labelText: '思考模式'),
              items: const <DropdownMenuItem<ReasoningModeDto>>[
                DropdownMenuItem(
                  value: ReasoningModeDto.auto,
                  child: Text('自动（按模型目录）'),
                ),
                DropdownMenuItem(
                  value: ReasoningModeDto.enabled,
                  child: Text('强制开启'),
                ),
                DropdownMenuItem(
                  value: ReasoningModeDto.disabled,
                  child: Text('强制关闭'),
                ),
              ],
              onChanged: (v) {
                if (v != null) setState(() => _reasoningMode = v);
              },
            ),
            const SizedBox(height: DuskSpacing.space3),
            DropdownButtonFormField<ReasoningEffortDto?>(
              key: const Key('preset_reasoning_effort_dropdown'),
              initialValue: _reasoningEffort,
              decoration: const InputDecoration(labelText: '思考强度'),
              items: const <DropdownMenuItem<ReasoningEffortDto?>>[
                DropdownMenuItem(value: null, child: Text('默认')),
                DropdownMenuItem(
                  value: ReasoningEffortDto.minimal,
                  child: Text('极简 (minimal)'),
                ),
                DropdownMenuItem(
                  value: ReasoningEffortDto.low,
                  child: Text('低 (low)'),
                ),
                DropdownMenuItem(
                  value: ReasoningEffortDto.medium,
                  child: Text('中 (medium)'),
                ),
                DropdownMenuItem(
                  value: ReasoningEffortDto.high,
                  child: Text('高 (high)'),
                ),
                DropdownMenuItem(
                  value: ReasoningEffortDto.max,
                  child: Text('最大 (max)'),
                ),
              ],
              onChanged: (v) => setState(() => _reasoningEffort = v),
            ),
            const SizedBox(height: DuskSpacing.space3),
            TextField(
              key: const Key('preset_reasoning_budget_input'),
              controller: _budgetTokensController,
              keyboardType: TextInputType.number,
              decoration: const InputDecoration(
                labelText: '思考预算 Tokens（可选）',
                hintText: '留空使用模型默认',
              ),
            ),
            const SizedBox(height: DuskSpacing.space3),
            DropdownButtonFormField<ReasoningDialectDto>(
              key: const Key('preset_reasoning_dialect_dropdown'),
              initialValue: _reasoningDialect,
              decoration: const InputDecoration(labelText: '协议方言'),
              items: const <DropdownMenuItem<ReasoningDialectDto>>[
                DropdownMenuItem(
                  value: ReasoningDialectDto.auto,
                  child: Text('自动识别'),
                ),
                DropdownMenuItem(
                  value: ReasoningDialectDto.deepSeek,
                  child: Text('DeepSeek'),
                ),
                DropdownMenuItem(
                  value: ReasoningDialectDto.openAiEffort,
                  child: Text('OpenAI reasoning_effort'),
                ),
                DropdownMenuItem(
                  value: ReasoningDialectDto.openRouter,
                  child: Text('OpenRouter'),
                ),
                DropdownMenuItem(
                  value: ReasoningDialectDto.qwenEnableThinking,
                  child: Text('Qwen enable_thinking'),
                ),
                DropdownMenuItem(
                  value: ReasoningDialectDto.glmThinking,
                  child: Text('GLM thinking'),
                ),
                DropdownMenuItem(
                  value: ReasoningDialectDto.none,
                  child: Text('不发送'),
                ),
              ],
              onChanged: (v) {
                if (v != null) setState(() => _reasoningDialect = v);
              },
            ),
            const SizedBox(height: DuskSpacing.space2),
            SwitchListTile.adaptive(
              key: const Key('preset_show_reasoning_switch'),
              contentPadding: EdgeInsets.zero,
              title: Text(
                '显示思考过程折叠块',
                style: DuskTypography.bodyCompact(colors.textPrimary),
              ),
              value: _showReasoning,
              onChanged: (v) => setState(() => _showReasoning = v),
            ),
            SwitchListTile.adaptive(
              key: const Key('preset_auto_context_switch'),
              contentPadding: EdgeInsets.zero,
              title: Text(
                '按模型目录自动匹配上下文上限',
                style: DuskTypography.bodyCompact(colors.textPrimary),
              ),
              value: _autoContextFromCatalog,
              onChanged: (v) => setState(() => _autoContextFromCatalog = v),
            ),
            const SizedBox(height: DuskSpacing.space2),
            TextField(
              key: const Key('preset_max_history_input'),
              controller: _maxHistoryController,
              keyboardType: TextInputType.number,
              decoration: const InputDecoration(
                labelText: '最大历史消息条数（可选）',
                hintText: '留空仅按 Token 预算裁剪',
              ),
            ),
            const SizedBox(height: DuskSpacing.space1),
            SwitchListTile.adaptive(
              key: const Key('preset_include_reasoning_history_switch'),
              contentPadding: EdgeInsets.zero,
              title: Text(
                '将历史思考内容带入上下文',
                style: DuskTypography.bodyCompact(colors.textPrimary),
              ),
              value: _includeReasoningInHistory,
              onChanged: (v) => setState(() => _includeReasoningInHistory = v),
            ),
            const SizedBox(height: DuskSpacing.space2),
            SwitchListTile.adaptive(
              key: const Key('preset_default_switch'),
              contentPadding: EdgeInsets.zero,
              title: Text(
                '设为新对话默认预设',
                style: DuskTypography.bodyCompact(colors.textPrimary),
              ),
              value: _setAsDefault,
              onChanged: (v) => setState(() => _setAsDefault = v),
            ),
            if (_validationError != null) ...<Widget>[
              const SizedBox(height: DuskSpacing.space2),
              Text(
                _validationError!,
                key: const Key('preset_validation_error'),
                style: DuskTypography.caption(colors.semanticDanger),
              ),
            ],
          ],
        ),
      ),
      actions: <Widget>[
        DuskPillButton(
          label: '取消',
          variant: DuskPillButtonVariant.subtle,
          onPressed: () => Navigator.of(context).pop(),
        ),
        DuskPillButton(
          key: const Key('preset_save_button'),
          label: '保存',
          onPressed: _submit,
        ),
      ],
    );
  }
}

/// Full-height sheet hosting the visual Prompt Manager for a single preset.
///
/// Kept out of [AlertDialog] on purpose: dialogs measure their content with
/// `IntrinsicWidth`, which a shrink-wrapping reorderable viewport cannot
/// satisfy. Here [ReorderableListView] is the primary scroller instead.
class _PromptManagerSheet extends StatefulWidget {
  const _PromptManagerSheet({required this.initial});

  final PresetDto initial;

  @override
  State<_PromptManagerSheet> createState() => _PromptManagerSheetState();
}

class _PromptManagerSheetState extends State<_PromptManagerSheet> {
  late List<PromptOrderItemDto> _promptOrder;
  late List<RegexScriptDto> _regexScripts;
  int _tab = 0;

  @override
  void initState() {
    super.initState();
    final existing = widget.initial.promptOrder;
    _promptOrder = List<PromptOrderItemDto>.from(
      existing.isEmpty ? buildDefaultPromptOrder() : existing,
    );
    _regexScripts = List<RegexScriptDto>.from(widget.initial.regexScripts);
  }

  /// Stable, unique widget keys for every prompt block row.
  ///
  /// Block IDs are unique in normal data; the occurrence suffix keeps keys
  /// unique even when an imported preset carries duplicated identifiers.
  List<String> _blockKeys() {
    final seen = <String, int>{};
    final keys = <String>[];
    for (final item in _promptOrder) {
      final occurrence = seen.update(
        item.id,
        (value) => value + 1,
        ifAbsent: () => 0,
      );
      keys.add(
        occurrence == 0
            ? 'prompt_block_${item.id}'
            : 'prompt_block_${item.id}#$occurrence',
      );
    }
    return keys;
  }

  /// Reorders one prompt block; `onReorderItem` already compensates for the
  /// removed item, so `newIndex` is the final insertion slot.
  void _reorderPromptBlock(int oldIndex, int newIndex) {
    setState(() {
      final moved = _promptOrder.removeAt(oldIndex);
      _promptOrder.insert(newIndex, moved);
    });
  }

  void _togglePromptBlock(int index, bool enabled) {
    setState(() {
      final item = _promptOrder[index];
      _promptOrder[index] = PromptOrderItemDto(
        id: item.id,
        kind: item.kind,
        enabled: enabled,
        role: item.role,
        content: item.content,
      );
    });
  }

  Future<void> _openCustomBlockEditor({int? index}) async {
    final existing = index == null ? null : _promptOrder[index];
    final takenIds = <String>{
      for (var i = 0; i < _promptOrder.length; i++)
        if (i != index) _promptOrder[i].id,
    };
    final result = await showDialog<_CustomPromptBlockResult>(
      context: context,
      builder:
          (dialogContext) =>
              _CustomPromptBlockDialog(initial: existing, takenIds: takenIds),
    );
    if (result == null || !mounted) {
      return;
    }
    setState(() {
      final next = PromptOrderItemDto(
        id: result.id,
        kind: PromptBlockKindDto.custom,
        enabled: existing?.enabled ?? true,
        role: result.role,
        content: result.content,
      );
      if (index == null) {
        _promptOrder.add(next);
      } else {
        _promptOrder[index] = next;
      }
    });
  }

  void _deletePromptBlock(int index) {
    setState(() => _promptOrder.removeAt(index));
  }

  void _restoreDefaultOrder() {
    setState(() => _promptOrder = restoreDefaultPromptOrder(_promptOrder));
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
    });
  }

  void _deleteRegexScript(int index) {
    setState(() => _regexScripts.removeAt(index));
  }

  void _submit() {
    final initial = widget.initial;
    Navigator.of(context).pop(
      PresetDto(
        id: initial.id,
        name: initial.name,
        providerProfileRef: initial.providerProfileRef,
        modelId: initial.modelId,
        maxContextTokens: initial.maxContextTokens,
        maxResponseTokens: initial.maxResponseTokens,
        sampling: initial.sampling,
        promptOrder: List<PromptOrderItemDto>.unmodifiable(_promptOrder),
        reasoning: initial.reasoning,
        context: initial.context,
        regexScripts: List<RegexScriptDto>.unmodifiable(_regexScripts),
        extensionsJson: initial.extensionsJson,
        updatedAt: initial.updatedAt,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final blockKeys = _blockKeys();
    final maxHeight =
        (MediaQuery.sizeOf(context).height -
            MediaQuery.viewInsetsOf(context).bottom) *
        0.85;

    return Padding(
      padding: EdgeInsets.only(bottom: MediaQuery.viewInsetsOf(context).bottom),
      child: ConstrainedBox(
        constraints: BoxConstraints(maxHeight: maxHeight),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            Padding(
              padding: const EdgeInsets.fromLTRB(
                DuskSpacing.pagePaddingHorizontal,
                DuskSpacing.space4,
                DuskSpacing.pagePaddingHorizontal,
                DuskSpacing.space3,
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  Text(
                    '编排提示词',
                    style: DuskTypography.title(colors.textPrimary),
                  ),
                  const SizedBox(height: DuskSpacing.space1),
                  Text(
                    '预设「${widget.initial.name}」',
                    style: DuskTypography.caption(colors.textSecondary),
                  ),
                  const SizedBox(height: DuskSpacing.space3),
                  Row(
                    children: <Widget>[
                      DuskOptionPill(
                        key: const Key('prompt_manager_tab_order'),
                        label: '提示词编排',
                        selected: _tab == 0,
                        onTap: () => setState(() => _tab = 0),
                      ),
                      const SizedBox(width: DuskSpacing.space2),
                      DuskOptionPill(
                        key: const Key('prompt_manager_tab_regex'),
                        label: '文本替换规则',
                        selected: _tab == 1,
                        onTap: () => setState(() => _tab = 1),
                      ),
                    ],
                  ),
                ],
              ),
            ),
            Expanded(
              child:
                  _tab == 0
                      ? _buildOrderTab(colors, blockKeys)
                      : _buildRegexTab(colors),
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(
                DuskSpacing.pagePaddingHorizontal,
                DuskSpacing.space3,
                DuskSpacing.pagePaddingHorizontal,
                DuskSpacing.space4,
              ),
              child: Row(
                mainAxisAlignment: MainAxisAlignment.end,
                children: <Widget>[
                  DuskPillButton(
                    key: const Key('prompt_manager_cancel_button'),
                    label: '取消',
                    variant: DuskPillButtonVariant.subtle,
                    onPressed: () => Navigator.of(context).pop(),
                  ),
                  const SizedBox(width: DuskSpacing.space3),
                  DuskPillButton(
                    key: const Key('prompt_manager_save_button'),
                    label: '保存',
                    onPressed: _submit,
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildOrderTab(DuskThemeColors colors, List<String> blockKeys) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Padding(
          padding: const EdgeInsets.symmetric(
            horizontal: DuskSpacing.pagePaddingHorizontal,
          ),
          child: Text(
            '拖动左侧手柄调整各块进入对话的先后顺序；关掉开关即可跳过这一块。',
            style: DuskTypography.caption(colors.textSecondary),
          ),
        ),
        const SizedBox(height: DuskSpacing.space3),
        Padding(
          padding: const EdgeInsets.symmetric(
            horizontal: DuskSpacing.pagePaddingHorizontal,
          ),
          child: Wrap(
            spacing: DuskSpacing.space2,
            runSpacing: DuskSpacing.space2,
            children: <Widget>[
              DuskPillButton(
                key: const Key('prompt_add_custom_button'),
                label: '新增自定义提示词块',
                icon: Icons.add_rounded,
                variant: DuskPillButtonVariant.subtle,
                onPressed: () => _openCustomBlockEditor(),
              ),
              DuskPillButton(
                key: const Key('prompt_restore_default_button'),
                label: '恢复默认顺序',
                icon: Icons.restart_alt_rounded,
                variant: DuskPillButtonVariant.subtle,
                onPressed: _restoreDefaultOrder,
              ),
            ],
          ),
        ),
        const SizedBox(height: DuskSpacing.space3),
        Expanded(
          child: ReorderableListView.builder(
            key: const Key('prompt_order_list'),
            padding: const EdgeInsets.symmetric(
              horizontal: DuskSpacing.pagePaddingHorizontal,
            ),
            buildDefaultDragHandles: false,
            itemCount: _promptOrder.length,
            onReorderItem: _reorderPromptBlock,
            itemBuilder: (context, index) {
              final item = _promptOrder[index];
              final isCustom = isCustomPromptBlock(item);
              return _PromptBlockRow(
                key: ValueKey<String>(blockKeys[index]),
                rowKey: blockKeys[index],
                index: index,
                item: item,
                onToggle: (value) => _togglePromptBlock(index, value),
                onEdit:
                    isCustom
                        ? () => _openCustomBlockEditor(index: index)
                        : null,
                onDelete: isCustom ? () => _deletePromptBlock(index) : null,
              );
            },
          ),
        ),
      ],
    );
  }

  Widget _buildRegexTab(DuskThemeColors colors) {
    return ListView(
      padding: const EdgeInsets.symmetric(
        horizontal: DuskSpacing.pagePaddingHorizontal,
      ),
      children: <Widget>[
        Text(
          '这些规则对所有使用该预设的对话生效，执行顺序为「先全局预设规则，后角色规则」。',
          key: const Key('preset_regex_order_note'),
          style: DuskTypography.caption(colors.textSecondary),
        ),
        const SizedBox(height: DuskSpacing.space3),
        Align(
          alignment: Alignment.centerLeft,
          child: DuskPillButton(
            key: const Key('preset_add_regex_button'),
            label: '新增规则',
            icon: Icons.add_rounded,
            variant: DuskPillButtonVariant.subtle,
            onPressed: () => _openRegexEditor(),
          ),
        ),
        const SizedBox(height: DuskSpacing.space3),
        if (_regexScripts.isEmpty)
          Text(
            '还没有规则。点击「新增规则」添加第一条。',
            style: DuskTypography.bodyCompact(colors.textMuted),
          )
        else
          for (var i = 0; i < _regexScripts.length; i++) ...<Widget>[
            _PresetRegexRow(
              index: i,
              script: _regexScripts[i],
              onToggle: (v) => _toggleRegexEnabled(i, v),
              onEdit: () => _openRegexEditor(index: i),
              onDelete: () => _deleteRegexScript(i),
            ),
            const SizedBox(height: DuskSpacing.space2),
          ],
      ],
    );
  }
}

class _PromptBlockRow extends StatelessWidget {
  const _PromptBlockRow({
    super.key,
    required this.rowKey,
    required this.index,
    required this.item,
    required this.onToggle,
    this.onEdit,
    this.onDelete,
  });

  final String rowKey;
  final int index;
  final PromptOrderItemDto item;
  final ValueChanged<bool> onToggle;
  final VoidCallback? onEdit;
  final VoidCallback? onDelete;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);

    return Container(
      margin: const EdgeInsets.only(bottom: DuskSpacing.space2),
      padding: const EdgeInsets.symmetric(
        horizontal: DuskSpacing.space2,
        vertical: DuskSpacing.space1,
      ),
      decoration: ShapeDecoration(
        color: colors.surfaceElevated2,
        shape: DuskRadius.squircle(
          DuskRadius.sm,
          side: BorderSide(color: colors.borderSubtle),
        ),
      ),
      child: Row(
        children: <Widget>[
          ReorderableDragStartListener(
            index: index,
            child: Padding(
              padding: const EdgeInsets.symmetric(
                horizontal: DuskSpacing.space1,
                vertical: DuskSpacing.space2,
              ),
              child: Icon(
                Icons.drag_indicator_rounded,
                key: Key('${rowKey}_drag'),
                size: 20,
                color: colors.textSecondary,
              ),
            ),
          ),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(
                  promptBlockLabel(item),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: DuskTypography.subtitle(colors.textPrimary),
                ),
                const SizedBox(height: 2),
                Text(
                  _blockSubtitle(item),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: DuskTypography.caption(colors.textSecondary),
                ),
              ],
            ),
          ),
          Switch(
            key: Key('${rowKey}_toggle'),
            value: item.enabled,
            onChanged: onToggle,
          ),
          if (onEdit != null)
            IconButton(
              key: Key('${rowKey}_edit'),
              tooltip: '编辑提示词块',
              constraints: const BoxConstraints(
                minWidth: DuskSpacing.minTouchTarget,
                minHeight: DuskSpacing.minTouchTarget,
              ),
              onPressed: onEdit,
              icon: Icon(Icons.edit_outlined, color: colors.textSecondary),
            ),
          if (onDelete != null)
            IconButton(
              key: Key('${rowKey}_delete'),
              tooltip: '删除提示词块',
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

class _PresetRegexRow extends StatelessWidget {
  const _PresetRegexRow({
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
      key: Key('preset_regex_row_$index'),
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
                  regexScriptSummary(script),
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: DuskTypography.caption(colors.textSecondary),
                ),
              ],
            ),
          ),
          Switch(
            key: Key('preset_regex_toggle_$index'),
            value: !script.disabled,
            onChanged: onToggle,
          ),
          IconButton(
            key: Key('preset_regex_edit_$index'),
            tooltip: '编辑规则',
            constraints: const BoxConstraints(
              minWidth: DuskSpacing.minTouchTarget,
              minHeight: DuskSpacing.minTouchTarget,
            ),
            onPressed: onEdit,
            icon: Icon(Icons.edit_outlined, color: colors.textSecondary),
          ),
          IconButton(
            key: Key('preset_regex_delete_$index'),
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

class _CustomPromptBlockDialog extends StatefulWidget {
  const _CustomPromptBlockDialog({this.initial, required this.takenIds});

  final PromptOrderItemDto? initial;
  final Set<String> takenIds;

  @override
  State<_CustomPromptBlockDialog> createState() =>
      _CustomPromptBlockDialogState();
}

class _CustomPromptBlockDialogState extends State<_CustomPromptBlockDialog> {
  late final TextEditingController _nameController;
  late final TextEditingController _contentController;
  late MessageRoleDto _role;
  String? _validationError;

  @override
  void initState() {
    super.initState();
    final initial = widget.initial;
    _nameController = TextEditingController(text: initial?.id ?? '');
    _contentController = TextEditingController(text: initial?.content ?? '');
    _role = initial?.role ?? MessageRoleDto.system;
  }

  @override
  void dispose() {
    _nameController.dispose();
    _contentController.dispose();
    super.dispose();
  }

  void _submit() {
    final name = _nameController.text.trim();
    if (name.isEmpty) {
      setState(() => _validationError = '请填写提示词块名称。');
      return;
    }
    if (name.length > _kMaxCustomBlockNameLength) {
      setState(() => _validationError = '名称请控制在 64 个字符以内。');
      return;
    }
    if (name.contains('\n') || name.contains('\r')) {
      setState(() => _validationError = '名称不能包含换行。');
      return;
    }
    if (isStandardPromptBlockId(name)) {
      setState(() => _validationError = '这个名称已被标准提示词块占用，请换一个。');
      return;
    }
    if (widget.takenIds.contains(name)) {
      setState(() => _validationError = '已有同名的提示词块，请换一个名称。');
      return;
    }
    if (_contentController.text.trim().isEmpty) {
      setState(() => _validationError = '请填写提示词块内容。');
      return;
    }
    Navigator.of(context).pop(
      _CustomPromptBlockResult(
        id: name,
        role: _role,
        content: _contentController.text,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);

    return AlertDialog(
      key: const Key('custom_block_dialog'),
      backgroundColor: colors.surfaceElevated1,
      scrollable: true,
      shape: DuskRadius.squircle(
        DuskRadius.lg,
        side: BorderSide(color: colors.borderStrong),
      ),
      title: Text(
        widget.initial == null ? '新增自定义提示词块' : '编辑自定义提示词块',
        style: DuskTypography.title(colors.textPrimary),
      ),
      content: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 420),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            TextField(
              key: const Key('custom_block_name_input'),
              controller: _nameController,
              decoration: const InputDecoration(
                labelText: '名称（同时作为标识）',
                hintText: '例如：风格补丁 / 结局引导',
              ),
            ),
            const SizedBox(height: DuskSpacing.space3),
            DropdownButtonFormField<MessageRoleDto>(
              key: const Key('custom_block_role_dropdown'),
              initialValue: _role,
              decoration: const InputDecoration(labelText: '以哪个身份发送'),
              items: const <DropdownMenuItem<MessageRoleDto>>[
                DropdownMenuItem(
                  value: MessageRoleDto.system,
                  child: Text('系统'),
                ),
                DropdownMenuItem(value: MessageRoleDto.user, child: Text('用户')),
                DropdownMenuItem(
                  value: MessageRoleDto.assistant,
                  child: Text('助手'),
                ),
              ],
              onChanged: (v) {
                if (v != null) setState(() => _role = v);
              },
            ),
            const SizedBox(height: DuskSpacing.space3),
            TextField(
              key: const Key('custom_block_content_input'),
              controller: _contentController,
              minLines: 3,
              maxLines: 8,
              decoration: const InputDecoration(
                labelText: '提示词内容',
                alignLabelWithHint: true,
              ),
            ),
            if (_validationError != null) ...<Widget>[
              const SizedBox(height: DuskSpacing.space2),
              Text(
                _validationError!,
                key: const Key('custom_block_validation_error'),
                style: DuskTypography.caption(colors.semanticDanger),
              ),
            ],
          ],
        ),
      ),
      actions: <Widget>[
        DuskPillButton(
          label: '取消',
          variant: DuskPillButtonVariant.subtle,
          onPressed: () => Navigator.of(context).pop(),
        ),
        DuskPillButton(
          key: const Key('custom_block_save_button'),
          label: '保存',
          onPressed: _submit,
        ),
      ],
    );
  }
}

String _blockSubtitle(PromptOrderItemDto item) {
  if (isCustomPromptBlock(item)) {
    final role = switch (item.role) {
      MessageRoleDto.user => '用户',
      MessageRoleDto.assistant => '助手',
      _ => '系统',
    };
    return '自定义块 · 以「$role」身份注入';
  }
  if (item.kind == PromptBlockKindDto.system) {
    return '标准块 · 内容见预设编辑页的全局系统提示词';
  }
  return '标准占位块 · 只能开关与拖动';
}

String _formatError(Object error) {
  DuskDiagnosticLog.record(
    DuskDiagnosticEntry(
      timestamp: DateTime.now(),
      category: 'preset',
      action: 'preset_operation',
      detail: error.toString(),
      outcome: 'error',
      errorCode: error is DuskError ? error.code.name : null,
    ),
  );
  return formatUserFriendlyError(error, fallback: '预设操作未能完成，请稍后重试。');
}
