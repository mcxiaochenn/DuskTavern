import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

/// Two-row IME-linked floating frosted glass composer dock (`GlassTier.standard`).
///
/// Row 1 holds a full-width multi-line text input for comfortable drafting;
/// Row 2 aligns quick reasoning/session toggles on the left and the circular
/// send/stop trigger on the right.
///
/// Accounts for 1 of the max 2 `BackdropFilter` nodes on [ChatScreen] when
/// [quality] is `full` or `balanced`, and skips `BackdropFilter` completely
/// under `GlassQuality.lowOverhead`.
class ComposerDock extends StatelessWidget {
  const ComposerDock({
    super.key,
    required this.controller,
    required this.focusNode,
    required this.quality,
    required this.isStreaming,
    this.isImpersonating = false,
    required this.activeProvider,
    required this.onSend,
    required this.onStop,
    required this.onConfigureProvider,
    this.pendingBranchLabel,
    this.onClearPendingBranch,
    this.reasoningOverride,
    this.onCycleReasoning,
    this.onPickReasoningEffort,
    this.authorNoteEnabled = false,
    this.onOpenAuthorNote,
    this.onImpersonate,
  });

  final TextEditingController controller;
  final FocusNode focusNode;
  final GlassQuality quality;
  final bool isStreaming;
  final bool isImpersonating;
  final ProviderProfile? activeProvider;
  final VoidCallback onSend;
  final VoidCallback onStop;
  final VoidCallback onConfigureProvider;
  final String? pendingBranchLabel;
  final VoidCallback? onClearPendingBranch;
  final ReasoningOverrideDto? reasoningOverride;
  final VoidCallback? onCycleReasoning;
  final VoidCallback? onPickReasoningEffort;
  final bool authorNoteEnabled;
  final VoidCallback? onOpenAuthorNote;
  final VoidCallback? onImpersonate;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final hasProvider = activeProvider != null;

    return Padding(
      padding: const EdgeInsets.fromLTRB(
        DuskSpacing.pagePaddingHorizontal,
        DuskSpacing.space1,
        DuskSpacing.pagePaddingHorizontal,
        DuskSpacing.space3,
      ),
      child: Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(
            maxWidth: DuskSpacing.maxReadingWidth,
          ),
          child: DuskGlassSurface(
            key: const Key('chat_composer_dock'),
            tier: GlassTier.standard,
            quality: quality,
            borderRadius: DuskRadius.xl,
            padding: const EdgeInsets.fromLTRB(
              DuskSpacing.space3,
              DuskSpacing.space2,
              DuskSpacing.space3,
              DuskSpacing.space2,
            ),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: <Widget>[
                if (pendingBranchLabel != null) ...<Widget>[
                  _BranchPendingBanner(
                    label: pendingBranchLabel!,
                    onClear: onClearPendingBranch,
                  ),
                  const SizedBox(height: DuskSpacing.space2),
                ],
                if (!hasProvider) ...<Widget>[
                  _ProviderSetupHint(
                    message: '请先配置模型服务，即可开始对话。',
                    actionLabel: '前往配置',
                    onAction: onConfigureProvider,
                  ),
                  const SizedBox(height: DuskSpacing.space2),
                ] else if (!activeProvider!.hasApiKey &&
                    !_isLocalEndpoint(activeProvider!.baseUrl)) ...<Widget>[
                  _ProviderSetupHint(
                    message:
                        '当前模型服务「${activeProvider!.name}」尚未保存 API Key，可能无法正常回复。',
                    actionLabel: '补填密钥',
                    onAction: onConfigureProvider,
                  ),
                  const SizedBox(height: DuskSpacing.space2),
                ],
                ValueListenableBuilder<TextEditingValue>(
                  valueListenable: controller,
                  builder: (context, value, _) {
                    final canSend =
                        hasProvider &&
                        !isStreaming &&
                        value.text.trim().isNotEmpty;

                    return CallbackShortcuts(
                      bindings: <ShortcutActivator, VoidCallback>{
                        const SingleActivator(
                          LogicalKeyboardKey.enter,
                          control: true,
                        ): () {
                          if (canSend) {
                            onSend();
                          }
                        },
                        const SingleActivator(
                          LogicalKeyboardKey.enter,
                          meta: true,
                        ): () {
                          if (canSend) {
                            onSend();
                          }
                        },
                      },
                      child: Column(
                        mainAxisSize: MainAxisSize.min,
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: <Widget>[
                          TextField(
                            key: const Key('chat_composer_input'),
                            controller: controller,
                            focusNode: focusNode,
                            enabled: hasProvider,
                            readOnly: isImpersonating,
                            minLines: 1,
                            maxLines: 5,
                            keyboardType: TextInputType.multiline,
                            textInputAction: TextInputAction.newline,
                            style: DuskTypography.body(colors.textPrimary),
                            decoration: InputDecoration(
                              isDense: true,
                              hintText:
                                  !hasProvider
                                      ? '请先配置模型服务…'
                                      : isImpersonating
                                      ? '正在为你构思下一句回复…'
                                      : isStreaming
                                      ? '正在接收回复，可继续输入下一句…'
                                      : '输入你的对话内容…',
                              hintStyle: DuskTypography.bodyCompact(
                                colors.textMuted,
                              ),
                              border: InputBorder.none,
                              contentPadding: const EdgeInsets.fromLTRB(
                                DuskSpacing.space2,
                                DuskSpacing.space2,
                                DuskSpacing.space2,
                                DuskSpacing.space1,
                              ),
                            ),
                          ),
                          const SizedBox(height: DuskSpacing.space1),
                          Row(
                            crossAxisAlignment: CrossAxisAlignment.center,
                            children: <Widget>[
                              if (onCycleReasoning != null)
                                _ReasoningQuickPill(
                                  overrideDto: reasoningOverride,
                                  onTap: onCycleReasoning!,
                                  onLongPress: onPickReasoningEffort,
                                ),
                              if (onOpenAuthorNote != null) ...<Widget>[
                                const SizedBox(width: DuskSpacing.space1),
                                _ComposerToolIcon(
                                  key: const Key('composer_author_note_button'),
                                  tooltip: '作者注释与会话设置',
                                  icon: Icons.edit_note_rounded,
                                  active: authorNoteEnabled,
                                  onTap: onOpenAuthorNote!,
                                ),
                              ],
                              if (onImpersonate != null) ...<Widget>[
                                const SizedBox(width: DuskSpacing.space1),
                                _ComposerToolIcon(
                                  key: const Key('composer_impersonate_button'),
                                  tooltip: '替我回复（AI 代写草稿）',
                                  icon: Icons.auto_fix_high_rounded,
                                  active: isImpersonating,
                                  onTap:
                                      (!hasProvider || isStreaming)
                                          ? null
                                          : onImpersonate,
                                ),
                              ],
                              const Spacer(),
                              if (isStreaming)
                                _ComposerActionButton(
                                  key: const Key('chat_stop_button'),
                                  tooltip: '中止生成',
                                  icon: Icons.stop_rounded,
                                  backgroundColor: colors.semanticDanger,
                                  foregroundColor: colors.textOnPrimary,
                                  onPressed: onStop,
                                )
                              else
                                _ComposerActionButton(
                                  key: const Key('chat_send_button'),
                                  tooltip: '发送消息',
                                  icon: Icons.arrow_upward_rounded,
                                  backgroundColor:
                                      canSend
                                          ? colors.brandPrimary
                                          : colors.surfaceElevated2,
                                  foregroundColor:
                                      canSend
                                          ? colors.textOnPrimary
                                          : colors.textMuted,
                                  onPressed: canSend ? onSend : null,
                                ),
                            ],
                          ),
                        ],
                      ),
                    );
                  },
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  static bool _isLocalEndpoint(String rawUrl) {
    final host = Uri.tryParse(rawUrl.trim())?.host.toLowerCase();
    return host == 'localhost' || host == '127.0.0.1' || host == '::1';
  }
}

class _BranchPendingBanner extends StatelessWidget {
  const _BranchPendingBanner({required this.label, this.onClear});

  final String label;
  final VoidCallback? onClear;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final bg = Color.alphaBlend(
      colors.brandTintSubtle,
      colors.surfaceElevated2,
    );

    return DecoratedBox(
      key: const Key('pending_branch_banner'),
      decoration: ShapeDecoration(
        color: bg,
        shape: DuskRadius.pillShape(
          side: BorderSide(color: colors.borderStrong),
        ),
      ),
      child: Row(
        children: <Widget>[
          const SizedBox(width: DuskSpacing.space3),
          Icon(Icons.call_split_rounded, size: 16, color: colors.brandPrimary),
          const SizedBox(width: DuskSpacing.space2),
          Expanded(
            child: Text(
              '从「$label」处新建对话分支',
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: DuskTypography.caption(colors.textPrimary),
            ),
          ),
          IconButton(
            key: const Key('clear_pending_branch_button'),
            tooltip: '取消分支',
            constraints: const BoxConstraints(
              minWidth: DuskSpacing.minTouchTarget,
              minHeight: DuskSpacing.minTouchTarget,
            ),
            onPressed: onClear,
            icon: Icon(Icons.close_rounded, size: 18, color: colors.textMuted),
          ),
        ],
      ),
    );
  }
}

class _ProviderSetupHint extends StatelessWidget {
  const _ProviderSetupHint({
    required this.message,
    required this.actionLabel,
    required this.onAction,
  });

  final String message;
  final String actionLabel;
  final VoidCallback onAction;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return DecoratedBox(
      decoration: ShapeDecoration(
        color: colors.semanticWarningTint,
        shape: DuskRadius.squircle(
          DuskRadius.sm,
          side: BorderSide(color: colors.semanticWarning),
        ),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: DuskSpacing.space3,
          vertical: DuskSpacing.space2,
        ),
        child: Row(
          children: <Widget>[
            Icon(
              Icons.warning_amber_rounded,
              size: 18,
              color: colors.semanticWarning,
            ),
            const SizedBox(width: DuskSpacing.space2),
            Expanded(
              child: Text(
                message,
                style: DuskTypography.caption(colors.textPrimary),
              ),
            ),
            const SizedBox(width: DuskSpacing.space2),
            DuskPillButton(
              key: const Key('composer_goto_providers'),
              label: actionLabel,
              variant: DuskPillButtonVariant.subtle,
              padding: const EdgeInsets.symmetric(
                horizontal: DuskSpacing.space3,
                vertical: DuskSpacing.space1,
              ),
              onPressed: onAction,
            ),
          ],
        ),
      ),
    );
  }
}

class _ReasoningQuickPill extends StatelessWidget {
  const _ReasoningQuickPill({
    required this.overrideDto,
    required this.onTap,
    this.onLongPress,
  });

  final ReasoningOverrideDto? overrideDto;
  final VoidCallback onTap;
  final VoidCallback? onLongPress;

  String? _effortShortLabel(ReasoningEffortDto? effort) {
    return switch (effort) {
      ReasoningEffortDto.minimal => '极简',
      ReasoningEffortDto.low => '低',
      ReasoningEffortDto.medium => '中',
      ReasoningEffortDto.high => '高',
      ReasoningEffortDto.max => '最大',
      null => null,
    };
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final mode = overrideDto?.mode ?? ReasoningModeDto.auto;
    final effortLabel = _effortShortLabel(overrideDto?.effort);
    final (tooltip, badgeText, icon, active) = switch (mode) {
      ReasoningModeDto.enabled => (
        '思考·开',
        effortLabel ?? '开',
        Icons.lightbulb_rounded,
        true,
      ),
      ReasoningModeDto.disabled => (
        '思考·关',
        '关',
        Icons.lightbulb_outline_rounded,
        false,
      ),
      ReasoningModeDto.auto => (
        '思考·自动',
        null,
        Icons.lightbulb_outline_rounded,
        false,
      ),
    };
    final bg =
        active
            ? Color.alphaBlend(
              colors.brandTintSubtle.withValues(alpha: 0.72),
              colors.surfaceElevated2,
            )
            : Colors.transparent;
    final fg = active ? colors.brandPrimary : colors.textSecondary;

    return Tooltip(
      message: '$tooltip（点击切换，长按选择强度）',
      child: Material(
        color: bg,
        shape: DuskRadius.pillShape(
          side: BorderSide(
            color:
                active
                    ? colors.brandPrimary.withValues(alpha: 0.55)
                    : Colors.transparent,
          ),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          key: const Key('composer_reasoning_pill'),
          customBorder: DuskRadius.pillShape(),
          onTap: onTap,
          onLongPress: onLongPress,
          child: ConstrainedBox(
            constraints: const BoxConstraints(
              minHeight: DuskSpacing.minTouchTarget,
              minWidth: DuskSpacing.minTouchTarget,
            ),
            child: Padding(
              padding: const EdgeInsets.symmetric(
                horizontal: DuskSpacing.space2 + 2,
              ),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: <Widget>[
                  Icon(icon, size: 19, color: fg),
                  if (badgeText != null) ...<Widget>[
                    const SizedBox(width: 4),
                    Text(
                      badgeText,
                      style: DuskTypography.caption(
                        fg,
                      ).copyWith(fontWeight: FontWeight.w600),
                    ),
                  ],
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _ComposerToolIcon extends StatelessWidget {
  const _ComposerToolIcon({
    super.key,
    required this.tooltip,
    required this.icon,
    required this.active,
    required this.onTap,
  });

  final String tooltip;
  final IconData icon;
  final bool active;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final enabled = onTap != null;
    final iconColor =
        !enabled
            ? colors.textMuted.withValues(alpha: 0.45)
            : active
            ? colors.brandPrimary
            : colors.textSecondary;
    return Tooltip(
      message: tooltip,
      child: Material(
        type: MaterialType.transparency,
        shape: const StadiumBorder(),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          customBorder: const StadiumBorder(),
          onTap: onTap,
          child: SizedBox.square(
            dimension: DuskSpacing.minTouchTarget,
            child: Center(
              child: Stack(
                clipBehavior: Clip.none,
                children: <Widget>[
                  Icon(icon, size: 20, color: iconColor),
                  if (active)
                    Positioned(
                      right: -2,
                      top: -2,
                      child: Container(
                        width: 7,
                        height: 7,
                        decoration: BoxDecoration(
                          color: colors.brandPrimary,
                          shape: BoxShape.circle,
                        ),
                      ),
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

class _ComposerActionButton extends StatelessWidget {
  const _ComposerActionButton({
    super.key,
    required this.tooltip,
    required this.icon,
    required this.backgroundColor,
    required this.foregroundColor,
    required this.onPressed,
  });

  final String tooltip;
  final IconData icon;
  final Color backgroundColor;
  final Color foregroundColor;
  final VoidCallback? onPressed;

  @override
  Widget build(BuildContext context) {
    return Tooltip(
      message: tooltip,
      child: Material(
        color: backgroundColor,
        shape: const StadiumBorder(),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          customBorder: const StadiumBorder(),
          onTap: onPressed,
          child: SizedBox.square(
            dimension: DuskSpacing.minTouchTarget,
            child: Center(child: Icon(icon, size: 21, color: foregroundColor)),
          ),
        ),
      ),
    );
  }
}
