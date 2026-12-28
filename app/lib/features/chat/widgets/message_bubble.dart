import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/features/chat/widgets/swipe_branch_bar.dart';
import 'package:dusk_tavern/features/gallery/gallery_screen.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_markdown_plus/flutter_markdown_plus.dart';

/// Zero-blur chat message bubble rendered inside the scrollable message stream.
///
/// Strictly enforces AGENTS.md §4.2 & DESIGN_SYSTEM.md §5.2: NEVER wraps
/// individual message items in `BackdropFilter`. Uses lightweight
/// [SquircleCard] surfaces, `flutter_markdown_plus` for streaming Markdown,
/// and a collapsible reasoning panel for chain-of-thought output.
class MessageBubble extends StatefulWidget {
  const MessageBubble({
    super.key,
    required this.msgId,
    required this.role,
    required this.speakerName,
    required this.content,
    this.reasoning,
    this.model,
    this.avatarBlob,
    this.activeSwipe = 0,
    this.swipeCount = 1,
    this.siblingBranches = const <ChatBranchOption>[],
    this.isStreaming = false,
    this.actionsDisabled = false,
    this.canRegenerate = false,
    this.regenerateTooltip = '重新生成',
    this.onSwitchSwipe,
    this.onSwitchBranch,
    this.onRegenerate,
    this.onForkFromHere,
    this.onCopy,
    this.onEdit,
    this.onDelete,
  });

  final String msgId;
  final MessageRoleDto role;
  final String speakerName;
  final String content;
  final String? reasoning;
  final String? model;
  final String? avatarBlob;
  final int activeSwipe;
  final int swipeCount;
  final List<ChatBranchOption> siblingBranches;
  final bool isStreaming;
  final bool actionsDisabled;
  final bool canRegenerate;
  final String regenerateTooltip;
  final ValueChanged<int>? onSwitchSwipe;
  final ValueChanged<String>? onSwitchBranch;
  final VoidCallback? onRegenerate;
  final VoidCallback? onForkFromHere;
  final VoidCallback? onCopy;
  final VoidCallback? onEdit;
  final VoidCallback? onDelete;

  @override
  State<MessageBubble> createState() => _MessageBubbleState();
}

class _MessageBubbleState extends State<MessageBubble> {
  bool _reasoningExpanded = false;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final isLight = Theme.of(context).brightness == Brightness.light;
    final isUser = widget.role == MessageRoleDto.user;
    final isSystem = widget.role == MessageRoleDto.system;

    final bubbleColor =
        isUser
            ? Color.alphaBlend(colors.brandTintSubtle, colors.surfaceElevated2)
            : isSystem
            ? colors.surfaceElevated2
            : colors.surfaceElevated1;

    final borderColor =
        widget.isStreaming
            ? colors.brandPrimary
            : isUser
            ? colors.borderStrong
            : colors.borderSubtle;

    final trimmedReasoning = widget.reasoning?.trim() ?? '';
    final hasReasoning = trimmedReasoning.isNotEmpty;
    final showActions =
        !widget.isStreaming &&
        (widget.swipeCount > 1 ||
            widget.siblingBranches.length > 1 ||
            widget.canRegenerate ||
            widget.onForkFromHere != null ||
            widget.onCopy != null ||
            widget.onEdit != null ||
            widget.onDelete != null);

    return Align(
      alignment:
          isUser
              ? Alignment.centerRight
              : isSystem
              ? Alignment.center
              : Alignment.centerLeft,
      child: ConstrainedBox(
        constraints: BoxConstraints(
          maxWidth: isUser ? 620 : DuskSpacing.maxReadingWidth,
        ),
        child: SquircleCard(
          key: Key('chat_bubble_${widget.msgId}'),
          borderRadius: DuskRadius.md,
          color: bubbleColor,
          borderColor: borderColor,
          padding: const EdgeInsets.fromLTRB(
            DuskSpacing.space4,
            DuskSpacing.space3,
            DuskSpacing.space4,
            DuskSpacing.space3,
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: <Widget>[
              _BubbleHeader(
                role: widget.role,
                speakerName: widget.speakerName,
                avatarBlob: widget.avatarBlob,
                model: widget.model,
                isStreaming: widget.isStreaming,
              ),
              if (hasReasoning) ...<Widget>[
                const SizedBox(height: DuskSpacing.space2),
                _ReasoningPanel(
                  msgId: widget.msgId,
                  reasoning: trimmedReasoning,
                  expanded: _reasoningExpanded,
                  isStreaming: widget.isStreaming,
                  onToggle: () {
                    setState(() => _reasoningExpanded = !_reasoningExpanded);
                  },
                ),
              ],
              const SizedBox(height: DuskSpacing.space2),
              if (widget.content.trim().isEmpty && widget.isStreaming)
                Text(
                  hasReasoning ? '思考中，等待正文输出…' : '正在生成回复…',
                  key: Key('streaming_placeholder_${widget.msgId}'),
                  style: DuskTypography.bodyCompact(colors.textMuted),
                )
              else
                MarkdownBody(
                  data: widget.content,
                  selectable: false,
                  softLineBreak: true,
                  styleSheet: _buildMarkdownStyleSheet(
                    colors,
                    isLight: isLight,
                  ),
                  imageBuilder:
                      (uri, title, alt) =>
                          MarkdownSafeImagePlaceholder(alt: alt),
                ),
              if (showActions) ...<Widget>[
                const SizedBox(height: DuskSpacing.space2),
                SwipeBranchBar(
                  msgId: widget.msgId,
                  activeSwipe: widget.activeSwipe,
                  swipeCount: widget.swipeCount,
                  siblingBranches: widget.siblingBranches,
                  canRegenerate: widget.canRegenerate,
                  regenerateTooltip: widget.regenerateTooltip,
                  disabled: widget.actionsDisabled,
                  onSwitchSwipe: widget.onSwitchSwipe,
                  onSwitchBranch: widget.onSwitchBranch,
                  onRegenerate: widget.onRegenerate,
                  onForkFromHere: widget.onForkFromHere,
                  onCopy: widget.onCopy,
                  onEdit: widget.onEdit,
                  onDelete: widget.onDelete,
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }

  MarkdownStyleSheet _buildMarkdownStyleSheet(
    DuskThemeColors colors, {
    required bool isLight,
  }) {
    final bodyStyle = DuskTypography.body(colors.textPrimary);
    final codeBlockBg = colors.surfaceCanvas;
    final codeForeground =
        isLight ? colors.brandPrimaryDeep : colors.brandSecondary;
    final blockquoteBg = Color.alphaBlend(
      colors.brandTintSubtle,
      colors.surfaceBase,
    );

    return MarkdownStyleSheet(
      p: bodyStyle,
      pPadding: const EdgeInsets.only(bottom: DuskSpacing.space2),
      h1: DuskTypography.display(colors.textPrimary),
      h2: DuskTypography.title(colors.textPrimary),
      h3: DuskTypography.subtitle(colors.textPrimary),
      strong: bodyStyle.copyWith(fontWeight: FontWeight.w600),
      em: bodyStyle.copyWith(
        fontStyle: FontStyle.italic,
        color: colors.textSecondary,
      ),
      code: DuskTypography.mono(
        codeForeground,
      ).copyWith(backgroundColor: Colors.transparent),
      codeblockDecoration: ShapeDecoration(
        color: codeBlockBg,
        shape: DuskRadius.squircle(
          DuskRadius.sm,
          side: BorderSide(color: colors.borderSubtle),
        ),
      ),
      codeblockPadding: const EdgeInsets.all(DuskSpacing.space3),
      blockquote: DuskTypography.bodyCompact(colors.textSecondary),
      blockquoteDecoration: BoxDecoration(
        color: blockquoteBg,
        border: Border(left: BorderSide(color: colors.brandPrimary, width: 3)),
      ),
      blockquotePadding: const EdgeInsets.symmetric(
        horizontal: DuskSpacing.space3,
        vertical: DuskSpacing.space2,
      ),
      horizontalRuleDecoration: BoxDecoration(
        border: Border(top: BorderSide(color: colors.borderSubtle, width: 1)),
      ),
      listBullet: bodyStyle.copyWith(color: colors.brandPrimary),
      a: bodyStyle.copyWith(
        color: colors.brandPrimary,
        decoration: TextDecoration.underline,
      ),
      blockSpacing: DuskSpacing.space2,
    );
  }
}

/// Safe offline placeholder rendered for Markdown images in v0.1.
///
/// Enforces AGENTS.md §3 by preventing untrusted Markdown from triggering
/// direct Dart `Image.network` or arbitrary `Image.file` reads bypassing Rust.
class MarkdownSafeImagePlaceholder extends StatelessWidget {
  const MarkdownSafeImagePlaceholder({super.key, this.alt});

  final String? alt;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final altText = alt?.trim();
    final label =
        (altText != null && altText.isNotEmpty)
            ? '图片：$altText'
            : '图片已拦截（离线安全模式）';

    return DecoratedBox(
      decoration: ShapeDecoration(
        color: colors.surfaceElevated2,
        shape: DuskRadius.squircle(
          DuskRadius.sm,
          side: BorderSide(color: colors.borderSubtle),
        ),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: DuskSpacing.space3,
          vertical: DuskSpacing.space2,
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: <Widget>[
            Icon(
              Icons.image_not_supported_outlined,
              size: 16,
              color: colors.textMuted,
            ),
            const SizedBox(width: DuskSpacing.space2),
            Flexible(
              child: Text(
                label,
                maxLines: 2,
                overflow: TextOverflow.ellipsis,
                style: DuskTypography.caption(colors.textSecondary),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _BubbleHeader extends StatelessWidget {
  const _BubbleHeader({
    required this.role,
    required this.speakerName,
    required this.avatarBlob,
    required this.model,
    required this.isStreaming,
  });

  final MessageRoleDto role;
  final String speakerName;
  final String? avatarBlob;
  final String? model;
  final bool isStreaming;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final isAssistant = role == MessageRoleDto.assistant;

    return Row(
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        if (isAssistant) ...<Widget>[
          ClipPath(
            clipper: DuskRadius.clipper(DuskRadius.squircle(DuskRadius.sm)),
            child: SizedBox(
              width: 28,
              height: 28,
              child: CharacterAvatarView(
                name: speakerName,
                avatarBlob: avatarBlob,
              ),
            ),
          ),
          const SizedBox(width: DuskSpacing.space2),
        ],
        Flexible(
          child: Text(
            speakerName.trim().isEmpty ? _defaultRoleLabel(role) : speakerName,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: DuskTypography.subtitle(
              isAssistant ? colors.brandSecondary : colors.textPrimary,
            ),
          ),
        ),
        if (model != null && model!.trim().isNotEmpty) ...<Widget>[
          const SizedBox(width: DuskSpacing.space2),
          Flexible(
            child: Text(
              model!.trim(),
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: DuskTypography.mono(colors.textMuted),
            ),
          ),
        ],
        if (isStreaming) ...<Widget>[
          const SizedBox(width: DuskSpacing.space2),
          DecoratedBox(
            decoration: ShapeDecoration(
              color: colors.semanticInfoTint,
              shape: DuskRadius.pillShape(),
            ),
            child: Padding(
              padding: const EdgeInsets.symmetric(
                horizontal: DuskSpacing.space2,
                vertical: 2,
              ),
              child: Text(
                '生成中',
                style: DuskTypography.caption(colors.semanticInfo),
              ),
            ),
          ),
        ],
      ],
    );
  }

  static String _defaultRoleLabel(MessageRoleDto role) {
    return switch (role) {
      MessageRoleDto.assistant => '角色',
      MessageRoleDto.user => '你',
      MessageRoleDto.system => '系统',
    };
  }
}

class _ReasoningPanel extends StatelessWidget {
  const _ReasoningPanel({
    required this.msgId,
    required this.reasoning,
    required this.expanded,
    required this.isStreaming,
    required this.onToggle,
  });

  final String msgId;
  final String reasoning;
  final bool expanded;
  final bool isStreaming;
  final VoidCallback onToggle;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final shape = DuskRadius.squircle(
      DuskRadius.sm,
      side: BorderSide(color: colors.borderSubtle),
    );

    return DecoratedBox(
      decoration: ShapeDecoration(color: colors.surfaceElevated2, shape: shape),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          Material(
            type: MaterialType.transparency,
            shape: shape,
            clipBehavior: Clip.antiAlias,
            child: InkWell(
              key: Key('reasoning_toggle_$msgId'),
              customBorder: shape,
              onTap: onToggle,
              child: ConstrainedBox(
                constraints: const BoxConstraints(
                  minHeight: DuskSpacing.minTouchTarget,
                ),
                child: Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: DuskSpacing.space3,
                    vertical: DuskSpacing.space2,
                  ),
                  child: Row(
                    children: <Widget>[
                      Icon(
                        Icons.psychology_outlined,
                        size: 16,
                        color: colors.semanticInfo,
                      ),
                      const SizedBox(width: DuskSpacing.space2),
                      Expanded(
                        child: Text(
                          isStreaming ? '思考过程（流式）' : '思考过程',
                          style: DuskTypography.caption(colors.textSecondary),
                        ),
                      ),
                      Icon(
                        expanded
                            ? Icons.keyboard_arrow_up_rounded
                            : Icons.keyboard_arrow_down_rounded,
                        size: 18,
                        color: colors.textMuted,
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ),
          if (expanded)
            Padding(
              padding: const EdgeInsets.fromLTRB(
                DuskSpacing.space3,
                0,
                DuskSpacing.space3,
                DuskSpacing.space3,
              ),
              child: Text(
                reasoning,
                key: Key('reasoning_body_$msgId'),
                style: DuskTypography.bodyCompact(colors.textSecondary),
              ),
            ),
        ],
      ),
    );
  }
}
