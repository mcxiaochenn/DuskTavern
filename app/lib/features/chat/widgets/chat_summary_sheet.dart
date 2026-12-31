import 'dart:math' as math;

import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';

/// Heavy frosted-glass modal sheet (`GlassTier.heavy`) for viewing, editing,
/// and generating the per-chat rolling story summary (short-term memory),
/// with optional auxiliary model selection.
class ChatSummarySheet extends StatefulWidget {
  const ChatSummarySheet({
    super.key,
    required this.initialSummary,
    required this.quality,
    required this.profiles,
    required this.onSave,
    required this.onGenerate,
    required this.onCancelJob,
  });

  final ChatStorySummaryDto initialSummary;
  final GlassQuality quality;
  final List<ProviderProfile> profiles;
  final Future<void> Function(ChatStorySummaryDto summary) onSave;
  final Future<ChatStorySummaryDto?> Function({
    required bool incremental,
    String? auxProviderProfileId,
    String? auxModelId,
    required ValueChanged<String> onPartialText,
    ValueChanged<String>? onJobStarted,
    ValueChanged<String>? onErrorMessage,
  })
  onGenerate;
  final Future<void> Function(String jobId) onCancelJob;

  @override
  State<ChatSummarySheet> createState() => _ChatSummarySheetState();
}

class _ChatSummarySheetState extends State<ChatSummarySheet> {
  late final TextEditingController _contentController;
  late final TextEditingController _auxModelController;
  late bool _enabled;
  late int _injectDepth;
  late int _autoEveryNTurns;
  String? _auxProviderProfileId;
  String? _coveredUntilMsgId;

  bool _isSaving = false;
  bool _isGenerating = false;
  bool _cancelRequested = false;
  String? _activeJobId;
  String? _errorText;

  static const List<(int, String)> _depthPresets = <(int, String)>[
    (8, '较靠前'),
    (4, '适中位置'),
    (1, '贴近最新'),
  ];

  static const List<(int, String)> _autoPresets = <(int, String)>[
    (0, '仅手动'),
    (10, '每 10 条'),
    (20, '每 20 条'),
    (30, '每 30 条'),
  ];

  @override
  void initState() {
    super.initState();
    final init = widget.initialSummary;
    _contentController = TextEditingController(text: init.content);
    _auxModelController = TextEditingController(text: init.auxModelId ?? '');
    _enabled = init.enabled;
    _injectDepth = init.injectDepth;
    _autoEveryNTurns = init.autoEveryNTurns;
    _coveredUntilMsgId = init.coveredUntilMsgId;
    final storedProfile = init.auxProviderProfileId?.trim();
    if (storedProfile != null &&
        storedProfile.isNotEmpty &&
        widget.profiles.any((p) => p.id == storedProfile)) {
      _auxProviderProfileId = storedProfile;
    } else {
      _auxProviderProfileId = null;
      _auxModelController.clear();
    }
  }

  @override
  void dispose() {
    if (_isGenerating) {
      _cancelRequested = true;
      if (_activeJobId != null) {
        widget.onCancelJob(_activeJobId!);
      }
    }
    _contentController.dispose();
    _auxModelController.dispose();
    super.dispose();
  }

  ChatStorySummaryDto _buildDto() {
    final trimmedModel = _auxModelController.text.trim();
    final effectiveAuxModel =
        (_auxProviderProfileId != null && trimmedModel.isNotEmpty)
            ? trimmedModel
            : null;
    return ChatStorySummaryDto(
      enabled: _enabled,
      content: _contentController.text.trim(),
      coveredUntilMsgId: _coveredUntilMsgId,
      injectDepth: _injectDepth,
      autoEveryNTurns: _autoEveryNTurns,
      auxProviderProfileId: _auxProviderProfileId,
      auxModelId: effectiveAuxModel,
    );
  }

  Future<void> _handleSave() async {
    if (_isSaving || _isGenerating) {
      return;
    }
    setState(() {
      _isSaving = true;
      _errorText = null;
    });
    try {
      await widget.onSave(_buildDto());
      if (mounted) {
        Navigator.of(context).pop(true);
      }
    } catch (error) {
      if (mounted) {
        setState(() {
          _isSaving = false;
          _errorText = formatUserFriendlyError(
            error,
            fallback: '保存剧情摘要失败，请稍后重试。',
          );
        });
      }
    }
  }

  Future<void> _handleGenerate({required bool incremental}) async {
    if (_isGenerating || _isSaving) {
      return;
    }
    final previousContent = _contentController.text;
    setState(() {
      _isGenerating = true;
      _cancelRequested = false;
      _activeJobId = null;
      _errorText = null;
    });

    final trimmedModel = _auxModelController.text.trim();
    final effectiveAuxModel =
        (_auxProviderProfileId != null && trimmedModel.isNotEmpty)
            ? trimmedModel
            : null;
    ChatStorySummaryDto? updated;
    try {
      updated = await widget.onGenerate(
        incremental: incremental,
        auxProviderProfileId: _auxProviderProfileId,
        auxModelId: effectiveAuxModel,
        onJobStarted: (jobId) {
          if (_cancelRequested || !mounted) {
            widget.onCancelJob(jobId);
            return;
          }
          setState(() => _activeJobId = jobId);
        },
        onPartialText: (text) {
          if (!mounted || _cancelRequested) {
            return;
          }
          _contentController.value = TextEditingValue(
            text: text,
            selection: TextSelection.collapsed(offset: text.length),
          );
        },
        onErrorMessage: (message) {
          if (mounted) {
            setState(() => _errorText = message);
          }
        },
      );
    } catch (error) {
      if (mounted) {
        setState(() {
          _errorText = formatUserFriendlyError(
            error,
            fallback: '生成剧情摘要失败，请稍后重试。',
          );
        });
      }
    } finally {
      if (mounted) {
        setState(() {
          _isGenerating = false;
          _activeJobId = null;
          if (updated != null) {
            _enabled = updated.enabled;
            _coveredUntilMsgId = updated.coveredUntilMsgId;
            _contentController.value = TextEditingValue(
              text: updated.content,
              selection: TextSelection.collapsed(
                offset: updated.content.length,
              ),
            );
          } else {
            // Restore previous summary text on failure/cancel so half-streamed
            // fragments are never accidentally saved over the original summary.
            _contentController.value = TextEditingValue(
              text: previousContent,
              selection: TextSelection.collapsed(
                offset: previousContent.length,
              ),
            );
          }
        });
      }
    }
  }

  Future<void> _handleStopGenerate() async {
    _cancelRequested = true;
    final jobId = _activeJobId;
    if (jobId != null && jobId.isNotEmpty) {
      await widget.onCancelJob(jobId);
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final bottomInset = MediaQuery.viewInsetsOf(context).bottom;
    final bottomSafe = MediaQuery.paddingOf(context).bottom;
    final bottomClearance = math.max(bottomInset, bottomSafe);
    final maxHeight = MediaQuery.sizeOf(context).height * 0.88;
    final hasAnchor =
        _coveredUntilMsgId != null && _coveredUntilMsgId!.trim().isNotEmpty;

    return Padding(
      padding: EdgeInsets.fromLTRB(
        DuskSpacing.space3,
        DuskSpacing.space4,
        DuskSpacing.space3,
        DuskSpacing.space3 + bottomClearance,
      ),
      child: Center(
        heightFactor: 1,
        child: ConstrainedBox(
          constraints: BoxConstraints(
            maxWidth: DuskSpacing.maxReadingWidth,
            maxHeight: maxHeight,
          ),
          child: DuskGlassSurface(
            key: const Key('chat_summary_glass_sheet'),
            tier: GlassTier.heavy,
            quality: widget.quality,
            borderRadius: DuskRadius.xl,
            padding: const EdgeInsets.fromLTRB(
              DuskSpacing.space5,
              DuskSpacing.space3,
              DuskSpacing.space5,
              DuskSpacing.space4,
            ),
            child: Material(
              type: MaterialType.transparency,
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: <Widget>[
                  Center(
                    child: Container(
                      width: 36,
                      height: 4,
                      decoration: BoxDecoration(
                        color: colors.borderStrong,
                        borderRadius: BorderRadius.circular(2),
                      ),
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space3),
                  Row(
                    children: <Widget>[
                      Expanded(
                        child: Text(
                          '剧情摘要（短期记忆）',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                      ),
                      IconButton(
                        key: const Key('chat_summary_close_button'),
                        tooltip: '关闭',
                        constraints: const BoxConstraints(
                          minWidth: DuskSpacing.minTouchTarget,
                          minHeight: DuskSpacing.minTouchTarget,
                        ),
                        onPressed: () => Navigator.of(context).pop(false),
                        icon: Icon(
                          Icons.close_rounded,
                          color: colors.textSecondary,
                        ),
                      ),
                    ],
                  ),
                  Flexible(
                    child: SingleChildScrollView(
                      child: Column(
                        mainAxisSize: MainAxisSize.min,
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: <Widget>[
                          SwitchListTile(
                            key: const Key('chat_summary_enabled_switch'),
                            contentPadding: EdgeInsets.zero,
                            value: _enabled,
                            onChanged:
                                _isGenerating
                                    ? null
                                    : (val) => setState(() => _enabled = val),
                            title: Text(
                              '启用剧情摘要',
                              style: DuskTypography.subtitle(
                                colors.textPrimary,
                              ),
                            ),
                            subtitle: Text(
                              '在长对话中自动注入前情提要，帮助角色牢记早前情节，且切换平行分支时不会串线。',
                              style: DuskTypography.caption(
                                colors.textSecondary,
                              ),
                            ),
                          ),
                          const SizedBox(height: DuskSpacing.space2),
                          TextField(
                            key: const Key('chat_summary_content_field'),
                            controller: _contentController,
                            readOnly: _isGenerating,
                            minLines: 4,
                            maxLines: 8,
                            style: DuskTypography.bodyCompact(
                              colors.textPrimary,
                            ),
                            decoration: InputDecoration(
                              labelText: '前情提要内容',
                              hintText: '可点击下方按钮自动总结，或随时手动补充与修改…',
                              labelStyle: DuskTypography.caption(
                                colors.textSecondary,
                              ),
                              hintStyle: DuskTypography.caption(
                                colors.textMuted,
                              ),
                              filled: true,
                              fillColor: colors.surfaceElevated1,
                              border: OutlineInputBorder(
                                borderRadius: BorderRadius.circular(
                                  DuskRadius.sm,
                                ),
                                borderSide: BorderSide(
                                  color: colors.borderSubtle,
                                ),
                              ),
                            ),
                          ),
                          const SizedBox(height: DuskSpacing.space2),
                          Wrap(
                            spacing: DuskSpacing.space2,
                            runSpacing: DuskSpacing.space2,
                            children: <Widget>[
                              if (_isGenerating)
                                DuskPillButton(
                                  key: const Key('chat_summary_stop_button'),
                                  label: '中止总结',
                                  icon: Icons.stop_rounded,
                                  variant: DuskPillButtonVariant.danger,
                                  onPressed: _handleStopGenerate,
                                )
                              else ...<Widget>[
                                DuskPillButton(
                                  key: const Key(
                                    'chat_summary_incremental_button',
                                  ),
                                  label: hasAnchor ? '增量更新摘要' : '立即总结当前对话',
                                  icon: Icons.auto_awesome_rounded,
                                  variant: DuskPillButtonVariant.primary,
                                  onPressed:
                                      () => _handleGenerate(incremental: true),
                                ),
                                if (hasAnchor)
                                  DuskPillButton(
                                    key: const Key('chat_summary_full_button'),
                                    label: '重新全量总结',
                                    icon: Icons.refresh_rounded,
                                    variant: DuskPillButtonVariant.secondary,
                                    onPressed:
                                        () =>
                                            _handleGenerate(incremental: false),
                                  ),
                              ],
                            ],
                          ),
                          const SizedBox(height: DuskSpacing.space4),
                          Text(
                            '注入位置',
                            style: DuskTypography.caption(colors.textSecondary),
                          ),
                          const SizedBox(height: DuskSpacing.space2),
                          Wrap(
                            spacing: DuskSpacing.space2,
                            runSpacing: DuskSpacing.space2,
                            children: <Widget>[
                              for (final (depthVal, label) in _depthPresets)
                                ChoiceChip(
                                  key: Key('chat_summary_depth_$depthVal'),
                                  label: Text(label),
                                  selected: _injectDepth == depthVal,
                                  onSelected:
                                      _isGenerating
                                          ? null
                                          : (_) => setState(
                                            () => _injectDepth = depthVal,
                                          ),
                                ),
                            ],
                          ),
                          const SizedBox(height: DuskSpacing.space3),
                          Text(
                            '自动增量总结频率',
                            style: DuskTypography.caption(colors.textSecondary),
                          ),
                          const SizedBox(height: DuskSpacing.space2),
                          Wrap(
                            spacing: DuskSpacing.space2,
                            runSpacing: DuskSpacing.space2,
                            children: <Widget>[
                              for (final (turnsVal, label) in _autoPresets)
                                ChoiceChip(
                                  key: Key('chat_summary_auto_$turnsVal'),
                                  label: Text(label),
                                  selected: _autoEveryNTurns == turnsVal,
                                  onSelected:
                                      _isGenerating
                                          ? null
                                          : (_) => setState(
                                            () => _autoEveryNTurns = turnsVal,
                                          ),
                                ),
                            ],
                          ),
                          const SizedBox(height: DuskSpacing.space3),
                          DropdownButtonFormField<String?>(
                            key: const Key('chat_summary_aux_provider_field'),
                            initialValue: _auxProviderProfileId,
                            decoration: InputDecoration(
                              labelText: '副模型服务（用于总结，节省主模型开销）',
                              labelStyle: DuskTypography.caption(
                                colors.textSecondary,
                              ),
                              filled: true,
                              fillColor: colors.surfaceElevated1,
                              border: OutlineInputBorder(
                                borderRadius: BorderRadius.circular(
                                  DuskRadius.sm,
                                ),
                                borderSide: BorderSide(
                                  color: colors.borderSubtle,
                                ),
                              ),
                            ),
                            items: <DropdownMenuItem<String?>>[
                              const DropdownMenuItem<String?>(
                                value: null,
                                child: Text('跟随当前对话默认模型'),
                              ),
                              for (final profile in widget.profiles)
                                DropdownMenuItem<String?>(
                                  value: profile.id,
                                  child: Text(
                                    '${profile.name}（${profile.defaultModelId}）',
                                    overflow: TextOverflow.ellipsis,
                                  ),
                                ),
                            ],
                            onChanged:
                                _isGenerating
                                    ? null
                                    : (val) => setState(() {
                                      _auxProviderProfileId = val;
                                      if (val == null) {
                                        _auxModelController.clear();
                                      }
                                    }),
                          ),
                          if (_auxProviderProfileId != null) ...<Widget>[
                            const SizedBox(height: DuskSpacing.space2),
                            TextField(
                              key: const Key('chat_summary_aux_model_field'),
                              controller: _auxModelController,
                              enabled: !_isGenerating,
                              style: DuskTypography.bodyCompact(
                                colors.textPrimary,
                              ),
                              decoration: InputDecoration(
                                labelText: '指定副模型名称（可选）',
                                hintText: '留空则使用该服务的默认模型',
                                labelStyle: DuskTypography.caption(
                                  colors.textSecondary,
                                ),
                                hintStyle: DuskTypography.caption(
                                  colors.textMuted,
                                ),
                                filled: true,
                                fillColor: colors.surfaceElevated1,
                                border: OutlineInputBorder(
                                  borderRadius: BorderRadius.circular(
                                    DuskRadius.sm,
                                  ),
                                  borderSide: BorderSide(
                                    color: colors.borderSubtle,
                                  ),
                                ),
                              ),
                            ),
                          ],
                          if (_errorText != null) ...<Widget>[
                            const SizedBox(height: DuskSpacing.space3),
                            Text(
                              _errorText!,
                              style: DuskTypography.caption(
                                colors.semanticDanger,
                              ),
                            ),
                          ],
                        ],
                      ),
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space3),
                  Divider(height: 1, color: colors.borderSubtle),
                  const SizedBox(height: DuskSpacing.space3),
                  Row(
                    mainAxisAlignment: MainAxisAlignment.end,
                    children: <Widget>[
                      DuskPillButton(
                        key: const Key('chat_summary_cancel_button'),
                        label: '取消',
                        variant: DuskPillButtonVariant.secondary,
                        onPressed: () => Navigator.of(context).pop(false),
                      ),
                      const SizedBox(width: DuskSpacing.space2),
                      DuskPillButton(
                        key: const Key('chat_summary_save_button'),
                        label: _isSaving ? '保存中…' : '保存设置',
                        variant: DuskPillButtonVariant.primary,
                        onPressed:
                            (_isSaving || _isGenerating) ? null : _handleSave,
                      ),
                    ],
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
