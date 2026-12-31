import 'package:dusk_tavern/core/providers/regex_sandbox_provider.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_option_pill.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Maximum accepted depth round value (mirrors the Rust `u32` boundary).
const int kRegexDepthMax = 0xFFFFFFFF;

/// Diagnostic codes emitted by the Rust regex pipeline for skipped scripts.
const String kRegexUnsupportedDiagnosticCode = 'RegexUnsupported';
const String kRegexBudgetExceededDiagnosticCode = 'RegexBudgetExceeded';

/// Dual-track execution mode of a regex script.
enum RegexScriptTrack {
  /// Replaces text for both the UI and the model (persisted result).
  both,

  /// Replaces only what the user sees; the stored message stays untouched.
  displayOnly,

  /// Replaces only what is sent to the model; the UI keeps the original text.
  promptOnly,
}

/// Opens the reusable regex script editor as a modal bottom sheet.
///
/// Returns the edited [RegexScriptDto], or `null` when the user cancels.
/// Shared by the character editor and the preset Prompt Manager so both
/// surfaces stay behaviorally identical.
Future<RegexScriptDto?> showRegexScriptEditorSheet(
  BuildContext context, {
  RegexScriptDto? initial,
  String title = '文本替换规则',
}) {
  final colors = DuskThemeColors.of(context);
  return showModalBottomSheet<RegexScriptDto>(
    context: context,
    isScrollControlled: true,
    useSafeArea: true,
    backgroundColor: colors.surfaceElevated1,
    shape: DuskRadius.squircleTop(
      DuskRadius.xl,
      side: BorderSide(color: colors.borderStrong),
    ),
    builder:
        (sheetContext) =>
            RegexScriptEditorSheet(initial: initial, title: title),
  );
}

/// Reusable editor for a single scoped [RegexScriptDto] with a live sandbox.
class RegexScriptEditorSheet extends ConsumerStatefulWidget {
  const RegexScriptEditorSheet({
    super.key,
    this.initial,
    this.title = '文本替换规则',
  });

  /// Existing script being edited; `null` creates a brand-new script.
  final RegexScriptDto? initial;

  final String title;

  @override
  ConsumerState<RegexScriptEditorSheet> createState() =>
      _RegexScriptEditorSheetState();
}

class _RegexScriptEditorSheetState
    extends ConsumerState<RegexScriptEditorSheet> {
  late final TextEditingController _nameController;
  late final TextEditingController _findController;
  late final TextEditingController _replaceController;
  late final TextEditingController _minDepthController;
  late final TextEditingController _maxDepthController;
  final TextEditingController _sampleController = TextEditingController();

  late final String _generatedId;
  late bool _enabled;
  late Set<RegexPlacementDto> _placements;
  late RegexScriptTrack _track;
  late RegexPlacementDto _sandboxPlacement;

  bool _isTesting = false;
  RegexTestResultDto? _result;
  String? _sandboxError;
  String? _validationError;

  @override
  void initState() {
    super.initState();
    final initial = widget.initial;
    _generatedId =
        'regex-${DateTime.now().microsecondsSinceEpoch.toRadixString(36)}';
    _nameController = TextEditingController(text: initial?.scriptName ?? '');
    _findController = TextEditingController(text: initial?.findRegex ?? '');
    _replaceController = TextEditingController(
      text: initial?.replaceString ?? '',
    );
    _minDepthController = TextEditingController(
      text: initial?.minDepth?.toString() ?? '',
    );
    _maxDepthController = TextEditingController(
      text: initial?.maxDepth?.toString() ?? '',
    );
    _enabled = !(initial?.disabled ?? false);
    _placements = <RegexPlacementDto>{...?initial?.placement};
    _track = switch (initial) {
      RegexScriptDto(displayOnly: true) => RegexScriptTrack.displayOnly,
      RegexScriptDto(promptOnly: true) => RegexScriptTrack.promptOnly,
      _ => RegexScriptTrack.both,
    };
    _sandboxPlacement =
        initial?.placement.isNotEmpty ?? false
            ? initial!.placement.first
            : RegexPlacementDto.userInput;
  }

  @override
  void dispose() {
    _nameController.dispose();
    _findController.dispose();
    _replaceController.dispose();
    _minDepthController.dispose();
    _maxDepthController.dispose();
    _sampleController.dispose();
    super.dispose();
  }

  List<RegexPlacementDto> _orderedPlacements() {
    return <RegexPlacementDto>[
      for (final placement in RegexPlacementDto.values)
        if (_placements.contains(placement)) placement,
    ];
  }

  int? _parseDepth(String raw) {
    final trimmed = raw.trim();
    if (trimmed.isEmpty) {
      return null;
    }
    final parsed = int.tryParse(trimmed);
    if (parsed == null || parsed < 0 || parsed > kRegexDepthMax) {
      return null;
    }
    return parsed;
  }

  bool _isDepthTextValid(String raw) {
    final trimmed = raw.trim();
    if (trimmed.isEmpty) {
      return true;
    }
    final parsed = int.tryParse(trimmed);
    return parsed != null && parsed >= 0 && parsed <= kRegexDepthMax;
  }

  RegexScriptDto _buildScript({required bool enabled}) {
    final initial = widget.initial;
    return RegexScriptDto(
      id: initial?.id.isNotEmpty ?? false ? initial!.id : _generatedId,
      scriptName: _nameController.text.trim(),
      findRegex: _findController.text,
      replaceString: _replaceController.text,
      placement: _orderedPlacements(),
      disabled: !enabled,
      displayOnly: _track == RegexScriptTrack.displayOnly,
      promptOnly: _track == RegexScriptTrack.promptOnly,
      minDepth: _parseDepth(_minDepthController.text),
      maxDepth: _parseDepth(_maxDepthController.text),
      extensionsJson: initial?.extensionsJson ?? '{}',
    );
  }

  int _sandboxDepth() {
    final min = _parseDepth(_minDepthController.text) ?? 0;
    final max = _parseDepth(_maxDepthController.text);
    if (max != null && min > max) {
      return max;
    }
    return min;
  }

  Future<void> _runSandbox() async {
    if (_isTesting) {
      return;
    }
    final sample = _sampleController.text;
    if (sample.trim().isEmpty) {
      setState(() {
        _result = null;
        _sandboxError = '请先输入一段测试文本。';
      });
      return;
    }
    if (_findController.text.trim().isEmpty) {
      setState(() {
        _result = null;
        _sandboxError = '请先填写匹配规则。';
      });
      return;
    }
    if (!_placements.contains(_sandboxPlacement)) {
      setState(() {
        _result = null;
        _sandboxError = '当前规则没有勾选这个作用范围，测试不会生效。';
      });
      return;
    }

    setState(() {
      _isTesting = true;
      _sandboxError = null;
    });

    try {
      final result = await ref
          .read(regexSandboxGatewayProvider)
          .testScript(
            script: _buildScript(enabled: true),
            sampleText: sample,
            placement: _sandboxPlacement,
            depth: _sandboxDepth(),
          );
      if (!mounted) {
        return;
      }
      setState(() {
        _result = result;
        _isTesting = false;
      });
    } catch (error) {
      DuskDiagnosticLog.record(
        DuskDiagnosticEntry(
          timestamp: DateTime.now(),
          category: 'ui',
          action: 'regex_sandbox_test',
          outcome: 'error',
          detail: error.toString(),
          errorCode: error is DuskError ? error.code.name : null,
        ),
      );
      if (!mounted) {
        return;
      }
      setState(() {
        _result = null;
        _isTesting = false;
        _sandboxError = formatUserFriendlyError(
          error,
          fallback: '测试未能完成，请稍后重试。',
        );
      });
    }
  }

  void _submit() {
    if (_nameController.text.trim().isEmpty) {
      setState(() => _validationError = '请填写规则名称。');
      return;
    }
    if (_findController.text.trim().isEmpty) {
      setState(() => _validationError = '请填写匹配规则。');
      return;
    }
    if (_placements.isEmpty) {
      setState(() => _validationError = '请至少选择一个作用范围。');
      return;
    }
    if (!_isDepthTextValid(_minDepthController.text) ||
        !_isDepthTextValid(_maxDepthController.text)) {
      setState(() => _validationError = '作用轮次请填写 0 以上的整数，留空表示不限。');
      return;
    }
    final min = _parseDepth(_minDepthController.text);
    final max = _parseDepth(_maxDepthController.text);
    if (min != null && max != null && min > max) {
      setState(() => _validationError = '起始轮次不能大于结束轮次。');
      return;
    }
    Navigator.of(context).pop(_buildScript(enabled: _enabled));
  }

  void _togglePlacement(RegexPlacementDto placement) {
    setState(() {
      if (!_placements.remove(placement)) {
        _placements.add(placement);
      } else if (_sandboxPlacement == placement && _placements.isNotEmpty) {
        _sandboxPlacement = _placements.first;
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final bottomInset = MediaQuery.viewInsetsOf(context).bottom;
    final maxSheetHeight = MediaQuery.sizeOf(context).height * 0.9;

    return Padding(
      padding: EdgeInsets.only(bottom: bottomInset),
      child: ConstrainedBox(
        constraints: BoxConstraints(maxHeight: maxSheetHeight),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            Center(
              child: Container(
                width: 36,
                height: 4,
                margin: const EdgeInsets.only(
                  top: DuskSpacing.space3,
                  bottom: DuskSpacing.space2,
                ),
                decoration: ShapeDecoration(
                  color: colors.borderStrong,
                  shape: DuskRadius.pillShape(),
                ),
              ),
            ),
            Flexible(
              child: SingleChildScrollView(
                padding: const EdgeInsets.fromLTRB(
                  DuskSpacing.pagePaddingHorizontal,
                  DuskSpacing.space2,
                  DuskSpacing.pagePaddingHorizontal,
                  DuskSpacing.space4,
                ),
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: <Widget>[
                    Text(
                      widget.initial == null
                          ? '新增${widget.title}'
                          : '编辑${widget.title}',
                      style: DuskTypography.title(colors.textPrimary),
                    ),
                    const SizedBox(height: DuskSpacing.space1),
                    Text(
                      '规则会按顺序对命中的文本做替换，可随时用下方测试区预览效果。',
                      style: DuskTypography.caption(colors.textSecondary),
                    ),
                    const SizedBox(height: DuskSpacing.space4),
                    TextField(
                      key: const Key('regex_sheet_name_field'),
                      controller: _nameController,
                      style: DuskTypography.bodyCompact(colors.textPrimary),
                      decoration: _fieldDecoration(colors, '规则名称'),
                    ),
                    SwitchListTile(
                      key: const Key('regex_sheet_enabled_switch'),
                      contentPadding: EdgeInsets.zero,
                      value: _enabled,
                      onChanged: (value) => setState(() => _enabled = value),
                      title: Text(
                        '启用这条规则',
                        style: DuskTypography.bodyCompact(colors.textPrimary),
                      ),
                      subtitle: Text(
                        '停用后规则会保留，但不会参与任何替换。',
                        style: DuskTypography.caption(colors.textSecondary),
                      ),
                    ),
                    TextField(
                      key: const Key('regex_sheet_find_field'),
                      controller: _findController,
                      style: DuskTypography.mono(colors.textPrimary),
                      decoration: _fieldDecoration(
                        colors,
                        '匹配规则',
                        hintText: '例如 /你好/gi 或直接填写文本',
                      ),
                    ),
                    const SizedBox(height: DuskSpacing.space3),
                    TextField(
                      key: const Key('regex_sheet_replace_field'),
                      controller: _replaceController,
                      style: DuskTypography.bodyCompact(colors.textPrimary),
                      decoration: _fieldDecoration(
                        colors,
                        '替换为',
                        hintText: '留空表示删除匹配到的内容',
                      ),
                    ),
                    const SizedBox(height: DuskSpacing.space4),
                    Text(
                      '作用范围（可多选）',
                      style: DuskTypography.subtitle(colors.textPrimary),
                    ),
                    const SizedBox(height: DuskSpacing.space2),
                    Wrap(
                      spacing: DuskSpacing.space2,
                      runSpacing: DuskSpacing.space2,
                      children: <Widget>[
                        for (final placement in RegexPlacementDto.values)
                          DuskOptionPill(
                            key: Key('regex_sheet_placement_${placement.name}'),
                            label: regexPlacementLabel(placement),
                            selected: _placements.contains(placement),
                            onTap: () => _togglePlacement(placement),
                          ),
                      ],
                    ),
                    const SizedBox(height: DuskSpacing.space4),
                    Text(
                      '生效方式',
                      style: DuskTypography.subtitle(colors.textPrimary),
                    ),
                    const SizedBox(height: DuskSpacing.space2),
                    Wrap(
                      spacing: DuskSpacing.space2,
                      runSpacing: DuskSpacing.space2,
                      children: <Widget>[
                        for (final track in RegexScriptTrack.values)
                          DuskOptionPill(
                            key: Key('regex_sheet_track_${track.name}'),
                            label: _trackLabel(track),
                            selected: _track == track,
                            onTap: () => setState(() => _track = track),
                          ),
                      ],
                    ),
                    const SizedBox(height: DuskSpacing.space2),
                    Text(
                      _trackDescription(_track),
                      style: DuskTypography.caption(colors.textSecondary),
                    ),
                    const SizedBox(height: DuskSpacing.space4),
                    Text(
                      '作用轮次（留空表示不限）',
                      style: DuskTypography.subtitle(colors.textPrimary),
                    ),
                    const SizedBox(height: DuskSpacing.space2),
                    Row(
                      children: <Widget>[
                        Expanded(
                          child: TextField(
                            key: const Key('regex_sheet_min_depth_field'),
                            controller: _minDepthController,
                            keyboardType: TextInputType.number,
                            style: DuskTypography.mono(colors.textPrimary),
                            decoration: _fieldDecoration(colors, '起始轮次'),
                          ),
                        ),
                        const SizedBox(width: DuskSpacing.space3),
                        Expanded(
                          child: TextField(
                            key: const Key('regex_sheet_max_depth_field'),
                            controller: _maxDepthController,
                            keyboardType: TextInputType.number,
                            style: DuskTypography.mono(colors.textPrimary),
                            decoration: _fieldDecoration(colors, '结束轮次'),
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: DuskSpacing.space5),
                    Divider(color: colors.borderSubtle, height: 1),
                    const SizedBox(height: DuskSpacing.space4),
                    Text(
                      '实时测试',
                      style: DuskTypography.title(colors.textPrimary),
                    ),
                    const SizedBox(height: DuskSpacing.space1),
                    Text(
                      '输入一段文本，立即查看这条规则会把它改成什么样子。',
                      style: DuskTypography.caption(colors.textSecondary),
                    ),
                    const SizedBox(height: DuskSpacing.space3),
                    TextField(
                      key: const Key('regex_sheet_sample_field'),
                      controller: _sampleController,
                      minLines: 2,
                      maxLines: 6,
                      style: DuskTypography.bodyCompact(colors.textPrimary),
                      decoration: _fieldDecoration(colors, '测试文本'),
                    ),
                    const SizedBox(height: DuskSpacing.space3),
                    Text(
                      '按哪个范围测试',
                      style: DuskTypography.caption(colors.textSecondary),
                    ),
                    const SizedBox(height: DuskSpacing.space2),
                    Wrap(
                      spacing: DuskSpacing.space2,
                      runSpacing: DuskSpacing.space2,
                      children: <Widget>[
                        for (final placement in RegexPlacementDto.values)
                          DuskOptionPill(
                            key: Key(
                              'regex_sandbox_placement_${placement.name}',
                            ),
                            label: regexPlacementLabel(placement),
                            selected: _sandboxPlacement == placement,
                            onTap:
                                () => setState(
                                  () => _sandboxPlacement = placement,
                                ),
                          ),
                      ],
                    ),
                    const SizedBox(height: DuskSpacing.space3),
                    Align(
                      alignment: Alignment.centerLeft,
                      child: DuskPillButton(
                        key: const Key('regex_sheet_run_button'),
                        label: '测试一下',
                        icon: Icons.play_arrow_rounded,
                        variant: DuskPillButtonVariant.secondary,
                        isLoading: _isTesting,
                        onPressed: _runSandbox,
                      ),
                    ),
                    if (_sandboxError != null) ...<Widget>[
                      const SizedBox(height: DuskSpacing.space3),
                      _SandboxBanner(
                        key: const Key('regex_sheet_sandbox_error'),
                        message: _sandboxError!,
                        foreground: colors.semanticDanger,
                        background: colors.semanticDangerTint,
                      ),
                    ],
                    if (_result != null) ...<Widget>[
                      const SizedBox(height: DuskSpacing.space3),
                      _SandboxResultPanel(
                        result: _result!,
                        ruleDisabled: !_enabled,
                      ),
                    ],
                    if (_validationError != null) ...<Widget>[
                      const SizedBox(height: DuskSpacing.space3),
                      Text(
                        _validationError!,
                        key: const Key('regex_sheet_error'),
                        style: DuskTypography.caption(colors.semanticDanger),
                      ),
                    ],
                  ],
                ),
              ),
            ),
            Divider(height: 1, color: colors.borderSubtle),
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
                    key: const Key('regex_sheet_cancel_button'),
                    label: '取消',
                    variant: DuskPillButtonVariant.subtle,
                    onPressed: () => Navigator.of(context).pop(),
                  ),
                  const SizedBox(width: DuskSpacing.space3),
                  DuskPillButton(
                    key: const Key('regex_sheet_save_button'),
                    label: '保存规则',
                    icon: Icons.check_rounded,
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
}

class _SandboxResultPanel extends StatelessWidget {
  const _SandboxResultPanel({required this.result, required this.ruleDisabled});

  final RegexTestResultDto result;
  final bool ruleDisabled;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final codes = <String>{
      for (final diagnostic in result.diagnostics) diagnostic.code,
    };

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        if (ruleDisabled)
          Padding(
            padding: const EdgeInsets.only(bottom: DuskSpacing.space2),
            child: Text(
              '这条规则当前已停用，下面展示的是启用后的效果。',
              style: DuskTypography.caption(colors.textSecondary),
            ),
          ),
        Text(
          result.matched ? '已命中并完成替换' : '没有命中，文本保持原样',
          key: const Key('regex_sheet_result_status'),
          style: DuskTypography.subtitle(
            result.matched ? colors.semanticSuccess : colors.textSecondary,
          ),
        ),
        const SizedBox(height: DuskSpacing.space2),
        Container(
          padding: const EdgeInsets.all(DuskSpacing.space3),
          decoration: ShapeDecoration(
            color: colors.surfaceElevated2,
            shape: DuskRadius.squircle(
              DuskRadius.sm,
              side: BorderSide(color: colors.borderSubtle),
            ),
          ),
          child: SelectableText(
            result.outputText,
            key: const Key('regex_sheet_result_output'),
            style: DuskTypography.bodyCompact(colors.textPrimary),
          ),
        ),
        if (codes.contains(kRegexUnsupportedDiagnosticCode)) ...<Widget>[
          const SizedBox(height: DuskSpacing.space3),
          _SandboxBanner(
            key: const Key('regex_sheet_diag_unsupported'),
            message: '该匹配规则包含暂不支持的语法，已自动跳过，原文保持不变。',
            foreground: colors.semanticDanger,
            background: colors.semanticDangerTint,
          ),
        ],
        if (codes.contains(kRegexBudgetExceededDiagnosticCode)) ...<Widget>[
          const SizedBox(height: DuskSpacing.space3),
          _SandboxBanner(
            key: const Key('regex_sheet_diag_budget'),
            message: '规则计算量超出安全上限，已自动跳过以防卡顿。',
            foreground: colors.semanticWarning,
            background: colors.semanticWarningTint,
          ),
        ],
        if (codes.any(
          (code) =>
              code != kRegexUnsupportedDiagnosticCode &&
              code != kRegexBudgetExceededDiagnosticCode,
        )) ...<Widget>[
          const SizedBox(height: DuskSpacing.space3),
          _SandboxBanner(
            key: const Key('regex_sheet_diag_other'),
            message: '这条规则未能完成处理，已自动跳过。',
            foreground: colors.semanticWarning,
            background: colors.semanticWarningTint,
          ),
        ],
      ],
    );
  }
}

class _SandboxBanner extends StatelessWidget {
  const _SandboxBanner({
    super.key,
    required this.message,
    required this.foreground,
    required this.background,
  });

  final String message;
  final Color foreground;
  final Color background;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.all(DuskSpacing.space3),
      decoration: ShapeDecoration(
        color: Color.alphaBlend(
          background,
          DuskThemeColors.of(context).surfaceElevated2,
        ),
        shape: DuskRadius.squircle(
          DuskRadius.sm,
          side: BorderSide(color: foreground.withValues(alpha: 0.35)),
        ),
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Icon(Icons.info_outline_rounded, size: 18, color: foreground),
          const SizedBox(width: DuskSpacing.space2),
          Expanded(
            child: Text(message, style: DuskTypography.bodyCompact(foreground)),
          ),
        ],
      ),
    );
  }
}

InputDecoration _fieldDecoration(
  DuskThemeColors colors,
  String label, {
  String? hintText,
}) {
  return InputDecoration(
    labelText: label,
    labelStyle: DuskTypography.caption(colors.textSecondary),
    hintText: hintText,
    hintStyle: DuskTypography.bodyCompact(colors.textMuted),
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

/// Plain-language label for a regex execution scope.
///
/// Shared by the character editor and the preset Prompt Manager so both
/// surfaces stay consistent.
String regexPlacementLabel(RegexPlacementDto placement) {
  return switch (placement) {
    RegexPlacementDto.userInput => '用户输入',
    RegexPlacementDto.aiOutput => 'AI 回复',
    RegexPlacementDto.worldInfo => '世界书',
  };
}

/// One-line scope + track summary shown on regex script list rows.
String regexScriptSummary(RegexScriptDto script) {
  final scopes = <String>[
    for (final placement in script.placement) regexPlacementLabel(placement),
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

String _trackLabel(RegexScriptTrack track) {
  return switch (track) {
    RegexScriptTrack.both => '同时生效',
    RegexScriptTrack.displayOnly => '仅界面展示',
    RegexScriptTrack.promptOnly => '仅发送给模型',
  };
}

String _trackDescription(RegexScriptTrack track) {
  return switch (track) {
    RegexScriptTrack.both => '替换结果会保存下来，界面与模型看到的内容一致。',
    RegexScriptTrack.displayOnly => '只改变界面上的显示效果，不会改动已保存的原消息。',
    RegexScriptTrack.promptOnly => '只改变发送给模型的内容，界面上仍然显示原文。',
  };
}
