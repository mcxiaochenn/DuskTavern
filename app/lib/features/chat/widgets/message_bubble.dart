import 'package:dusk_tavern/core/providers/appearance/motion_settings_provider.dart';
import 'package:dusk_tavern/core/providers/appearance/typography_settings_provider.dart';
import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_palette.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_motion.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/features/chat/widgets/swipe_branch_bar.dart';
import 'package:dusk_tavern/features/gallery/gallery_screen.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_markdown_plus/flutter_markdown_plus.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
// ignore: depend_on_referenced_packages
import 'package:markdown/markdown.dart' as md;

/// Display-only inline syntax highlighting spoken dialogue inside quotes
/// (`"..."`, `“...”`, `「...」`, `『...』`) without mutating stored message text.
class DialogueQuoteSyntax extends md.InlineSyntax {
  DialogueQuoteSyntax()
    : super(
        r'(?:"[^"\n]{1,400}"|“[^”\n]{1,400}”|「[^」\n]{1,400}」|『[^』\n]{1,400}』)',
      );

  @override
  bool onMatch(md.InlineParser parser, Match match) {
    final text = match[0];
    if (text == null || text.isEmpty) {
      return false;
    }
    parser.addNode(md.Element.text('dq', text));
    return true;
  }
}

class _DialogueQuoteBuilder extends MarkdownElementBuilder {
  _DialogueQuoteBuilder(this.style);

  final TextStyle style;

  @override
  Widget? visitElementAfterWithContext(
    BuildContext context,
    md.Element element,
    TextStyle? preferredStyle,
    TextStyle? parentStyle,
  ) {
    return Text.rich(TextSpan(text: element.textContent, style: style));
  }
}

/// Formats an ISO-8601 message timestamp into `YYYY-MM-DD HH:mm:ss` in local
/// time. Returns `null` when [raw] is empty or unparseable.
String? formatChatMessageTimestamp(String? raw) {
  if (raw == null || raw.trim().isEmpty) {
    return null;
  }
  final parsed = DateTime.tryParse(raw.trim());
  if (parsed == null) {
    return null;
  }
  final local = parsed.toLocal();
  String two(int n) => n.toString().padLeft(2, '0');
  return '${local.year}-${two(local.month)}-${two(local.day)} '
      '${two(local.hour)}:${two(local.minute)}:${two(local.second)}';
}

/// Zero-blur four-part chat message unit rendered inside the scrollable
/// message stream:
/// 1. External header (circular avatar + speaker name + timestamp)
/// 2. Standalone collapsible deep-thinking card (above the text bubble)
/// 3. Pure text bubble ([SquircleCard], zero header/action clutter)
/// 4. External airy action footer (icons + right-aligned token count)
///
/// Strictly enforces AGENTS.md §4.2 & DESIGN_SYSTEM.md §5.2: NEVER wraps
/// individual message items in `BackdropFilter`.
class MessageBubble extends ConsumerStatefulWidget {
  const MessageBubble({
    super.key,
    required this.msgId,
    required this.role,
    required this.speakerName,
    required this.content,
    this.createdAt,
    this.reasoning,
    this.model,
    this.avatarBlob,
    this.activeSwipe = 0,
    this.swipeCount = 1,
    this.mergedSwipeIndexes = const <int>[],
    this.siblingBranches = const <ChatBranchOption>[],
    this.isStreaming = false,
    this.isHidden = false,
    this.actionsDisabled = false,
    this.canRegenerate = false,
    this.regenerateTooltip = '重新生成',
    this.canContinue = false,
    this.isLatestAssistant = false,
    this.isActionsExpanded = false,
    this.onToggleActions,
    this.tokenCount,
    this.onSwitchSwipe,
    this.onSwitchBranch,
    this.onRegenerate,
    this.onContinue,
    this.onToggleHidden,
    this.onForkFromHere,
    this.onCopy,
    this.onEdit,
    this.onDelete,
  });

  final String msgId;
  final MessageRoleDto role;
  final String speakerName;
  final String content;
  final String? createdAt;
  final String? reasoning;
  final String? model;
  final String? avatarBlob;
  final int activeSwipe;
  final int swipeCount;

  /// Candidate indices carrying a synchronization merge origin.
  final List<int> mergedSwipeIndexes;
  final List<ChatBranchOption> siblingBranches;
  final bool isStreaming;
  final bool isHidden;
  final bool actionsDisabled;
  final bool canRegenerate;
  final String regenerateTooltip;
  final bool canContinue;
  final bool isLatestAssistant;
  final bool isActionsExpanded;
  final VoidCallback? onToggleActions;
  final int? tokenCount;
  final ValueChanged<int>? onSwitchSwipe;
  final ValueChanged<String>? onSwitchBranch;
  final VoidCallback? onRegenerate;
  final VoidCallback? onContinue;
  final VoidCallback? onToggleHidden;
  final VoidCallback? onForkFromHere;
  final VoidCallback? onCopy;
  final VoidCallback? onEdit;
  final VoidCallback? onDelete;

  @override
  ConsumerState<MessageBubble> createState() => _MessageBubbleState();
}

class _MessageBubbleState extends ConsumerState<MessageBubble> {
  bool _reasoningExpanded = false;
  bool _hiddenPreviewExpanded = false;

  @override
  void didUpdateWidget(covariant MessageBubble oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!widget.isHidden && oldWidget.isHidden && _hiddenPreviewExpanded) {
      _hiddenPreviewExpanded = false;
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final hasBg = DuskUiStyleTheme.of(context).hasBackgroundImage;
    final isLight = Theme.of(context).brightness == Brightness.light;
    final typo = ref.watch(typographySettingsProvider);
    final motion = ref.watch(motionSettingsProvider);
    final disableAnimations =
        MediaQuery.maybeOf(context)?.disableAnimations ?? false;
    final isUser = widget.role == MessageRoleDto.user;
    final isSystem = widget.role == MessageRoleDto.system;
    final isFlat = typo.layout == ChatLayoutStyle.flat;

    final bubbleColor =
        isFlat
            ? colors.surfaceCanvas
            : isUser
            ? (isLight
                ? Color.alphaBlend(
                  colors.brandTintSubtle.withValues(alpha: 0.45),
                  colors.surfaceElevated1,
                )
                : Color.alphaBlend(
                  colors.brandTintSubtle,
                  colors.surfaceElevated2,
                ))
            : isSystem
            ? colors.surfaceElevated2
            : colors.surfaceElevated1;

    final borderColor =
        isFlat
            ? Colors.transparent
            : widget.isStreaming
            ? colors.brandPrimary
            : hasBg
            ? (isLight
                ? Colors.white.withValues(alpha: 0.78)
                : colors.glassTopHighlight)
            : isUser
            ? colors.borderStrong
            : colors.borderSubtle;

    final trimmedReasoning = widget.reasoning?.trim() ?? '';
    final hasReasoning = trimmedReasoning.isNotEmpty;
    final hasAnyAction =
        !widget.isStreaming &&
        (widget.swipeCount > 1 ||
            widget.siblingBranches.length > 1 ||
            widget.canRegenerate ||
            widget.canContinue ||
            widget.onToggleHidden != null ||
            widget.onForkFromHere != null ||
            widget.onCopy != null ||
            widget.onEdit != null ||
            widget.onDelete != null);

    if (widget.isHidden && !widget.isStreaming && !_hiddenPreviewExpanded) {
      final displayName =
          widget.speakerName.trim().isEmpty
              ? (isUser ? '你' : (isSystem ? '系统' : '角色'))
              : widget.speakerName.trim();
      final collapsedCard = SquircleCard(
        key: Key('chat_hidden_banner_${widget.msgId}'),
        borderRadius: DuskRadius.sm,
        color: colors.surfaceElevated2.withValues(alpha: 0.56),
        borderColor: colors.borderSubtle,
        padding: const EdgeInsets.symmetric(
          horizontal: DuskSpacing.space3,
          vertical: DuskSpacing.space2,
        ),
        child: Row(
          children: <Widget>[
            Icon(
              Icons.visibility_off_outlined,
              size: 16,
              color: colors.textMuted,
            ),
            const SizedBox(width: DuskSpacing.space2),
            Expanded(
              child: Text(
                '已隐藏「$displayName」的此条消息（不参与对话上下文）',
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: DuskTypography.caption(colors.textSecondary),
              ),
            ),
            TextButton(
              key: Key('chat_hidden_preview_${widget.msgId}'),
              onPressed: () => setState(() => _hiddenPreviewExpanded = true),
              style: TextButton.styleFrom(
                minimumSize: const Size(44, 32),
                padding: const EdgeInsets.symmetric(
                  horizontal: DuskSpacing.space2,
                ),
                foregroundColor: colors.textSecondary,
              ),
              child: const Text('查看'),
            ),
            if (widget.onToggleHidden != null && !widget.actionsDisabled)
              TextButton(
                key: Key('chat_hidden_restore_${widget.msgId}'),
                onPressed: widget.onToggleHidden,
                style: TextButton.styleFrom(
                  minimumSize: const Size(44, 32),
                  padding: const EdgeInsets.symmetric(
                    horizontal: DuskSpacing.space2,
                  ),
                  foregroundColor: colors.brandPrimary,
                ),
                child: const Text('恢复'),
              ),
          ],
        ),
      );
      return ConstrainedBox(
        constraints: BoxConstraints(maxWidth: typo.maxReadingWidthDp),
        child: collapsedCard,
      );
    }

    final animDuration =
        disableAnimations || motion.level == MotionLevel.off
            ? Duration.zero
            : motion.level == MotionLevel.reduced
            ? DuskMotion.reducedFade
            : DuskMotion.short;

    final speechColor =
        typo.speechColor != null
            ? DuskPalette.ensureContrast(typo.speechColor!, bubbleColor)
            : null;

    final formattedTime = formatChatMessageTimestamp(widget.createdAt);

    final pureBody =
        widget.content.trim().isEmpty && widget.isStreaming
            ? Text(
              hasReasoning ? '思考中，等待正文输出…' : '正在生成回复…',
              key: Key('streaming_placeholder_${widget.msgId}'),
              style: DuskTypography.bodyCompact(colors.textMuted),
            )
            : MarkdownBody(
              data: widget.content,
              selectable: false,
              softLineBreak: true,
              inlineSyntaxes:
                  speechColor != null
                      ? <md.InlineSyntax>[DialogueQuoteSyntax()]
                      : null,
              builders:
                  speechColor != null
                      ? <String, MarkdownElementBuilder>{
                        'dq': _DialogueQuoteBuilder(
                          _baseBodyStyle(
                            colors,
                            bubbleColor,
                            typo,
                          ).copyWith(color: speechColor),
                        ),
                      }
                      : const <String, MarkdownElementBuilder>{},
              styleSheet: _buildMarkdownStyleSheet(
                colors,
                bubbleColor: bubbleColor,
                typo: typo,
                isLight: isLight,
              ),
              imageBuilder:
                  (uri, title, alt) => MarkdownSafeImagePlaceholder(alt: alt),
            );

    final maxUserW = (typo.maxReadingWidthDp * 0.84).clamp(280.0, 560.0);

    final Widget textBubble =
        isFlat
            ? Container(
              key: Key('chat_bubble_${widget.msgId}'),
              padding: const EdgeInsets.symmetric(
                horizontal: DuskSpacing.space2,
                vertical: DuskSpacing.space2,
              ),
              child: pureBody,
            )
            : SquircleCard(
              key: Key('chat_bubble_${widget.msgId}'),
              borderRadius: DuskRadius.md,
              color: bubbleColor,
              borderColor: borderColor,
              padding: const EdgeInsets.symmetric(
                horizontal: DuskSpacing.space4,
                vertical: DuskSpacing.space3,
              ),
              child: pureBody,
            );

    final Widget constrainedBubble =
        isFlat
            ? textBubble
            : isUser
            ? ConstrainedBox(
              constraints: BoxConstraints(maxWidth: maxUserW),
              child: textBubble,
            )
            : textBubble;

    final Widget column = Column(
      crossAxisAlignment:
          isFlat
              ? CrossAxisAlignment.stretch
              : isUser
              ? CrossAxisAlignment.end
              : isSystem
              ? CrossAxisAlignment.center
              : CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        _ExternalMessageHeader(
          key: Key('chat_header_${widget.msgId}'),
          role: widget.role,
          speakerName: widget.speakerName,
          avatarBlob: typo.showAvatars ? widget.avatarBlob : null,
          showAvatar: typo.showAvatars,
          timestamp: formattedTime,
          isStreaming: widget.isStreaming,
        ),
        const SizedBox(height: DuskSpacing.space2),
        if (hasReasoning) ...<Widget>[
          _StandaloneReasoningCard(
            msgId: widget.msgId,
            reasoning: trimmedReasoning,
            expanded: _reasoningExpanded,
            isStreaming: widget.isStreaming,
            animDuration: animDuration,
            thoughtColor:
                typo.thoughtColor != null
                    ? DuskPalette.ensureContrast(
                      typo.thoughtColor!,
                      colors.surfaceElevated1,
                    )
                    : null,
            onToggle: () {
              setState(() => _reasoningExpanded = !_reasoningExpanded);
            },
          ),
          const SizedBox(height: DuskSpacing.space2),
        ],
        if (widget.isHidden && _hiddenPreviewExpanded) ...<Widget>[
          Row(
            children: <Widget>[
              Icon(
                Icons.visibility_off_outlined,
                size: 14,
                color: colors.textMuted,
              ),
              const SizedBox(width: DuskSpacing.space1),
              Expanded(
                child: Text(
                  '此楼层已隐藏（不发给模型）',
                  style: DuskTypography.caption(colors.textMuted),
                ),
              ),
              TextButton(
                key: Key('chat_hidden_collapse_${widget.msgId}'),
                onPressed: () => setState(() => _hiddenPreviewExpanded = false),
                style: TextButton.styleFrom(
                  minimumSize: const Size(44, 28),
                  padding: const EdgeInsets.symmetric(
                    horizontal: DuskSpacing.space2,
                  ),
                  foregroundColor: colors.textSecondary,
                ),
                child: const Text('收起'),
              ),
            ],
          ),
          const SizedBox(height: DuskSpacing.space1),
        ],
        Opacity(
          opacity: widget.isHidden ? 0.65 : 1.0,
          child: constrainedBubble,
        ),
        if (widget.mergedSwipeIndexes.isNotEmpty) ...<Widget>[
          const SizedBox(height: DuskSpacing.space2),
          _MergedCandidatesBadge(
            msgId: widget.msgId,
            activeSwipe: widget.activeSwipe,
            swipeCount: widget.swipeCount,
            mergedIndexes: widget.mergedSwipeIndexes,
            onSelect: widget.onSwitchSwipe,
          ),
        ],
        if (hasAnyAction) ...<Widget>[
          const SizedBox(height: 2),
          SwipeBranchBar(
            key: Key('chat_actions_${widget.msgId}'),
            msgId: widget.msgId,
            activeSwipe: widget.activeSwipe,
            swipeCount: widget.swipeCount,
            siblingBranches: widget.siblingBranches,
            canRegenerate: widget.canRegenerate,
            regenerateTooltip: widget.regenerateTooltip,
            canContinue: widget.canContinue,
            isHidden: widget.isHidden,
            disabled: widget.actionsDisabled,
            isUser: isUser,
            tokenCount: typo.showTokenBadges ? widget.tokenCount : null,
            mode:
                widget.isActionsExpanded
                    ? MessageActionBarMode.expanded
                    : MessageActionBarMode.compact,
            onSwitchSwipe: widget.onSwitchSwipe,
            onSwitchBranch: widget.onSwitchBranch,
            onRegenerate: widget.onRegenerate,
            onContinue: widget.onContinue,
            onToggleHidden: widget.onToggleHidden,
            onForkFromHere: widget.onForkFromHere,
            onCopy: widget.onCopy,
            onEdit: widget.onEdit,
            onDelete: widget.onDelete,
          ),
        ],
      ],
    );

    if (isFlat) {
      return Container(
        decoration: BoxDecoration(
          border: Border(bottom: BorderSide(color: colors.borderSubtle)),
        ),
        padding: const EdgeInsets.symmetric(vertical: DuskSpacing.space2),
        child: column,
      );
    }

    return ConstrainedBox(
      constraints: BoxConstraints(maxWidth: typo.maxReadingWidthDp),
      child: column,
    );
  }

  TextStyle _baseBodyStyle(
    DuskThemeColors colors,
    Color bubbleColor,
    TypographySettings typo,
  ) {
    final fg =
        typo.narrationColor != null
            ? DuskPalette.ensureContrast(typo.narrationColor!, bubbleColor)
            : colors.textPrimary;
    return DuskTypography.body(fg).copyWith(
      fontFamily: typo.fontFamilyOverride,
      fontSize: typo.chatFontSize,
      height: typo.lineHeight,
      letterSpacing: typo.letterSpacing,
    );
  }

  MarkdownStyleSheet _buildMarkdownStyleSheet(
    DuskThemeColors colors, {
    required Color bubbleColor,
    required TypographySettings typo,
    required bool isLight,
  }) {
    final bodyStyle = _baseBodyStyle(colors, bubbleColor, typo);
    final actionFg =
        typo.actionColor != null
            ? DuskPalette.ensureContrast(typo.actionColor!, bubbleColor)
            : colors.textSecondary;
    final codeBlockBg = colors.surfaceCanvas;
    final inlineCodeBg =
        isLight
            ? colors.surfaceElevated2.withValues(alpha: 0.85)
            : colors.surfaceCanvas.withValues(alpha: 0.72);
    final codeForeground =
        isLight ? colors.brandPrimaryDeep : colors.brandSecondary;
    final blockquoteBg = Color.alphaBlend(
      colors.brandTintSubtle,
      colors.surfaceBase,
    );

    return MarkdownStyleSheet(
      p: bodyStyle,
      pPadding: EdgeInsets.only(bottom: typo.paragraphSpacing),
      h1: DuskTypography.display(colors.textPrimary),
      h2: DuskTypography.title(colors.textPrimary),
      h3: DuskTypography.subtitle(colors.textPrimary),
      strong: bodyStyle.copyWith(fontWeight: FontWeight.w600),
      em: bodyStyle.copyWith(fontStyle: FontStyle.italic, color: actionFg),
      code: DuskTypography.mono(codeForeground).copyWith(
        fontSize: (typo.chatFontSize - 1.5).clamp(11.0, 18.0),
        backgroundColor: inlineCodeBg,
      ),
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
      blockSpacing: typo.paragraphSpacing,
    );
  }
}

/// Safe offline placeholder rendered for Markdown images.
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

class _ExternalMessageHeader extends StatelessWidget {
  const _ExternalMessageHeader({
    super.key,
    required this.role,
    required this.speakerName,
    required this.avatarBlob,
    required this.showAvatar,
    required this.timestamp,
    required this.isStreaming,
  });

  final MessageRoleDto role;
  final String speakerName;
  final String? avatarBlob;
  final bool showAvatar;
  final String? timestamp;
  final bool isStreaming;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final hasBg = DuskUiStyleTheme.of(context).hasBackgroundImage;
    final isLight = Theme.of(context).brightness == Brightness.light;
    final isUser = role == MessageRoleDto.user;
    final isSystem = role == MessageRoleDto.system;

    final displayName =
        speakerName.trim().isEmpty
            ? (isUser ? '你' : (isSystem ? '系统' : '角色'))
            : speakerName.trim();

    final textShadows =
        hasBg
            ? <Shadow>[
              Shadow(
                color: (isLight ? Colors.white : Colors.black).withValues(
                  alpha: isLight ? 0.65 : 0.55,
                ),
                blurRadius: 6,
              ),
            ]
            : null;

    final nameStyle = DuskTypography.bodyCompact(
      colors.textPrimary.withValues(alpha: hasBg ? 0.92 : 0.88),
    ).copyWith(
      fontSize: 13.5,
      fontWeight: FontWeight.w600,
      height: 1.2,
      shadows: textShadows,
    );

    final timeStyle = DuskTypography.caption(
      hasBg
          ? colors.textPrimary.withValues(alpha: isLight ? 0.62 : 0.72)
          : colors.textMuted,
    ).copyWith(fontSize: 11.5, height: 1.25, shadows: textShadows);

    if (isSystem) {
      return Row(
        mainAxisSize: MainAxisSize.min,
        children: <Widget>[
          Text(displayName, style: nameStyle),
          if (timestamp != null) ...<Widget>[
            const SizedBox(width: DuskSpacing.space2),
            Text(timestamp!, style: timeStyle),
          ],
        ],
      );
    }

    final avatar =
        showAvatar
            ? ClipOval(
              child: SizedBox(
                width: 34,
                height: 34,
                child: CharacterAvatarView(
                  name: displayName,
                  avatarBlob: avatarBlob,
                ),
              ),
            )
            : null;

    final metaColumn = Flexible(
      child: Column(
        crossAxisAlignment:
            isUser ? CrossAxisAlignment.end : CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: <Widget>[
          Row(
            mainAxisSize: MainAxisSize.min,
            children: <Widget>[
              Flexible(
                child: Text(
                  displayName,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: nameStyle,
                ),
              ),
              if (isStreaming) ...<Widget>[
                const SizedBox(width: DuskSpacing.space2),
                SizedBox(
                  width: 11,
                  height: 11,
                  child: CircularProgressIndicator(
                    strokeWidth: 1.6,
                    color: colors.brandPrimary,
                  ),
                ),
              ],
            ],
          ),
          if (timestamp != null) ...<Widget>[
            const SizedBox(height: 2),
            Text(
              timestamp!,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: timeStyle,
            ),
          ],
        ],
      ),
    );

    return Row(
      mainAxisAlignment:
          isUser ? MainAxisAlignment.end : MainAxisAlignment.start,
      crossAxisAlignment: CrossAxisAlignment.center,
      children:
          isUser
              ? <Widget>[
                metaColumn,
                if (avatar != null) ...<Widget>[
                  const SizedBox(width: DuskSpacing.space2 + 2),
                  avatar,
                ],
              ]
              : <Widget>[
                if (avatar != null) ...<Widget>[
                  avatar,
                  const SizedBox(width: DuskSpacing.space2 + 2),
                ],
                metaColumn,
              ],
    );
  }
}

class _StandaloneReasoningCard extends StatelessWidget {
  const _StandaloneReasoningCard({
    required this.msgId,
    required this.reasoning,
    required this.expanded,
    required this.isStreaming,
    required this.animDuration,
    this.thoughtColor,
    required this.onToggle,
  });

  final String msgId;
  final String reasoning;
  final bool expanded;
  final bool isStreaming;
  final Duration animDuration;
  final Color? thoughtColor;
  final VoidCallback onToggle;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final fg = thoughtColor ?? colors.textSecondary;

    return SquircleCard(
      key: Key('reasoning_card_$msgId'),
      borderRadius: DuskRadius.md,
      color: colors.surfaceElevated1,
      padding: EdgeInsets.zero,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: <Widget>[
          Material(
            type: MaterialType.transparency,
            child: InkWell(
              key: Key('reasoning_toggle_$msgId'),
              onTap: onToggle,
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: DuskSpacing.space4,
                  vertical: DuskSpacing.space3,
                ),
                child: Row(
                  children: <Widget>[
                    Icon(
                      Icons.lightbulb_outline_rounded,
                      size: 18,
                      color:
                          isStreaming
                              ? colors.brandPrimary
                              : colors.textSecondary,
                    ),
                    const SizedBox(width: DuskSpacing.space2),
                    Text(
                      isStreaming ? '深度思考中…' : '深度思考',
                      style: DuskTypography.bodyCompact(
                        colors.textPrimary.withValues(alpha: 0.85),
                      ).copyWith(fontWeight: FontWeight.w500),
                    ),
                    const Spacer(),
                    Icon(
                      expanded
                          ? Icons.keyboard_arrow_up_rounded
                          : Icons.keyboard_arrow_down_rounded,
                      size: 20,
                      color: colors.textMuted,
                    ),
                  ],
                ),
              ),
            ),
          ),
          AnimatedSize(
            duration: animDuration,
            curve: Curves.easeOutCubic,
            alignment: Alignment.topCenter,
            child:
                expanded
                    ? Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      mainAxisSize: MainAxisSize.min,
                      children: <Widget>[
                        Divider(
                          height: 1,
                          indent: DuskSpacing.space4,
                          endIndent: DuskSpacing.space4,
                          color: colors.borderSubtle,
                        ),
                        Padding(
                          padding: const EdgeInsets.fromLTRB(
                            DuskSpacing.space4,
                            DuskSpacing.space3,
                            DuskSpacing.space4,
                            DuskSpacing.space3,
                          ),
                          child: Text(
                            reasoning,
                            key: Key('reasoning_body_$msgId'),
                            style: DuskTypography.bodyCompact(fg),
                          ),
                        ),
                      ],
                    )
                    : const SizedBox.shrink(),
          ),
        ],
      ),
    );
  }
}

/// Lightweight "merged version" badge shown when a message carries
/// synchronization merge candidates.
///
/// Tapping the badge opens the candidate list so the user can inspect every
/// reply; switching stays view-only and never rewrites stored content.
class _MergedCandidatesBadge extends StatelessWidget {
  const _MergedCandidatesBadge({
    required this.msgId,
    required this.activeSwipe,
    required this.swipeCount,
    required this.mergedIndexes,
    this.onSelect,
  });

  final String msgId;
  final int activeSwipe;
  final int swipeCount;
  final List<int> mergedIndexes;
  final ValueChanged<int>? onSelect;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final background = Color.alphaBlend(
      colors.brandTintSubtle,
      colors.surfaceElevated2,
    );

    return PopupMenuButton<int>(
      key: Key('merged_badge_$msgId'),
      tooltip: '查看各候选回复',
      onSelected: (index) => onSelect?.call(index),
      itemBuilder:
          (ctx) => <PopupMenuEntry<int>>[
            for (var i = 0; i < swipeCount; i++)
              PopupMenuItem<int>(
                key: Key('merged_candidate_${msgId}_$i'),
                value: i,
                child: Row(
                  children: <Widget>[
                    Icon(
                      i == activeSwipe
                          ? Icons.check_rounded
                          : Icons.circle_outlined,
                      size: 16,
                      color:
                          i == activeSwipe
                              ? colors.brandPrimary
                              : colors.textMuted,
                    ),
                    const SizedBox(width: DuskSpacing.space2),
                    Text(
                      mergedIndexes.contains(i)
                          ? '候选 ${i + 1}（同步合并）'
                          : '候选 ${i + 1}',
                      style: DuskTypography.bodyCompact(colors.textPrimary),
                    ),
                  ],
                ),
              ),
          ],
      child: DecoratedBox(
        decoration: ShapeDecoration(
          color: background,
          shape: DuskRadius.pillShape(
            side: BorderSide(color: colors.brandSecondary),
          ),
        ),
        child: ConstrainedBox(
          constraints: const BoxConstraints(
            minHeight: DuskSpacing.minTouchTarget,
          ),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: DuskSpacing.space3),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: <Widget>[
                Icon(
                  Icons.merge_rounded,
                  size: 16,
                  color: colors.brandSecondary,
                ),
                const SizedBox(width: DuskSpacing.space1),
                Text(
                  '已合并版本',
                  style: DuskTypography.caption(colors.brandSecondary),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
