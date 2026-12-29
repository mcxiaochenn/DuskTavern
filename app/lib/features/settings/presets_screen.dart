import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

const int _kMaxU32 = 0xFFFFFFFF;

/// Model sampling & system prompt Preset management screen (`/settings/presets`).
class PresetsScreen extends ConsumerStatefulWidget {
  const PresetsScreen({super.key});

  @override
  ConsumerState<PresetsScreen> createState() => _PresetsScreenState();
}

class _PresetsScreenState extends ConsumerState<PresetsScreen> {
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
                            onEdit: () => _openPresetEditor(existing: preset),
                            onToggleDefault:
                                () => _toggleDefault(
                                  preset,
                                  preset.id == value.defaultPresetId,
                                ),
                            onDelete: () => _confirmDelete(preset),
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
    required this.onEdit,
    required this.onToggleDefault,
    required this.onDelete,
  });

  final PresetDto preset;
  final bool isDefault;
  final VoidCallback onEdit;
  final VoidCallback onToggleDefault;
  final VoidCallback onDelete;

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
                  size: 20,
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
