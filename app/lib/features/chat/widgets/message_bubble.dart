import 'package:dusk_tavern/core/providers/appearance/typography_settings_provider.dart';
import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_palette.dart';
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

/// Zero-blur chat message bubble rendered inside the scrollable message stream.
///
/// Strictly enforces AGENTS.md §4.2 & DESIGN_SYSTEM.md §5.2: NEVER wraps
/// individual message items in `BackdropFilter`. Uses lightweight
/// [SquircleCard] surfaces, `flutter_markdown_plus` for streaming Markdown,
/// typography customization, and a collapsible reasoning panel.
class MessageBubble extends ConsumerStatefulWidget {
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
    this.mergedSwipeIndexes = const <int>[],
    this.siblingBranches = const <ChatBranchOption>[],
    this.isStreaming = false,
    this.actionsDisabled = false,
    this.canRegenerate = false,
    this.regenerateTooltip = '重新生成',
    this.tokenCount,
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

  /// Candidate indices carrying a synchronization merge origin.
  final List<int> mergedSwipeIndexes;
  final List<ChatBranchOption> siblingBranches;
  final bool isStreaming;
  final bool actionsDisabled;
  final bool canRegenerate;
  final String regenerateTooltip;
  final int? tokenCount;
  final ValueChanged<int>? onSwitchSwipe;
  final ValueChanged<String>? onSwitchBranch;
  final VoidCallback? onRegenerate;
  final VoidCallback? onForkFromHere;
  final VoidCallback? onCopy;
  final VoidCallback? onEdit;
  final VoidCallback? onDelete;

  @override
  ConsumerState<MessageBubble> createState() => _MessageBubbleState();
}

class _MessageBubbleState extends ConsumerState<MessageBubble> {
  bool _reasoningExpanded = false;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final isLight = Theme.of(context).brightness == Brightness.light;
    final typo = ref.watch(typographySettingsProvider);
    final isUser = widget.role == MessageRoleDto.user;
    final isSystem = widget.role == MessageRoleDto.system;
    final isFlat = typo.layout == ChatLayoutStyle.flat;

    final bubbleColor =
        isFlat
            ? colors.surfaceCanvas
            : isUser
            ? Color.alphaBlend(colors.brandTintSubtle, colors.surfaceElevated2)
            : isSystem
            ? colors.surfaceElevated2
            : colors.surfaceElevated1;

    final borderColor =
        isFlat
            ? Colors.transparent
            : widget.isStreaming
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

    final speechColor =
        typo.speechColor != null
            ? DuskPalette.ensureContrast(typo.speechColor!, bubbleColor)
            : null;

    final contentBody = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        _BubbleHeader(
          role: widget.role,
          speakerName: widget.speakerName,
          avatarBlob: typo.showAvatars ? widget.avatarBlob : null,
          showAvatar: typo.showAvatars,
          model: widget.model,
          tokenCount: typo.showTokenBadges ? widget.tokenCount : null,
          isStreaming: widget.isStreaming,
        ),
        if (hasReasoning) ...<Widget>[
          const SizedBox(height: DuskSpacing.space2),
          _ReasoningPanel(
            msgId: widget.msgId,
            reasoning: trimmedReasoning,
            expanded: _reasoningExpanded,
            isStreaming: widget.isStreaming,
            thoughtColor:
                typo.thoughtColor != null
                    ? DuskPalette.ensureContrast(
                      typo.thoughtColor!,
                      colors.surfaceBase,
                    )
                    : null,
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
    );

    final maxW =
        isFlat
            ? typo.maxReadingWidthDp
            : isUser
            ? (typo.maxReadingWidthDp * 0.82).clamp(480.0, 760.0)
            : typo.maxReadingWidthDp;

    return Align(
      alignment:
          isFlat
              ? Alignment.center
              : isUser
              ? Alignment.centerRight
              : isSystem
              ? Alignment.center
              : Alignment.centerLeft,
      child: ConstrainedBox(
        constraints: BoxConstraints(maxWidth: maxW),
        child:
            isFlat
                ? Container(
                  key: Key('chat_bubble_${widget.msgId}'),
                  padding: const EdgeInsets.symmetric(
                    horizontal: DuskSpacing.space2,
                    vertical: DuskSpacing.space3,
                  ),
                  decoration: BoxDecoration(
                    border: Border(
                      bottom: BorderSide(color: colors.borderSubtle),
                    ),
                  ),
                  child: contentBody,
                )
                : SquircleCard(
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
                  child: contentBody,
                ),
      ),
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

class _BubbleHeader extends StatelessWidget {
  const _BubbleHeader({
    required this.role,
    required this.speakerName,
    required this.avatarBlob,
    required this.showAvatar,
    required this.model,
    required this.tokenCount,
    required this.isStreaming,
  });

  final MessageRoleDto role;
  final String speakerName;
  final String? avatarBlob;
  final bool showAvatar;
  final String? model;
  final int? tokenCount;
  final bool isStreaming;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final isAssistant = role == MessageRoleDto.assistant;

    return Row(
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        if (isAssistant && showAvatar) ...<Widget>[
          ClipPath(
            clipper: DuskRadius.clipper(DuskRadius.squircle(DuskRadius.sm)),
            child: SizedBox(
              width: 24,
              height: 24,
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
            speakerName.trim().isEmpty
                ? (role == MessageRoleDto.user ? '你' : '角色')
                : speakerName,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: DuskTypography.caption(
              isAssistant ? colors.brandPrimary : colors.textSecondary,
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
              style: DuskTypography.mono(
                colors.textMuted,
              ).copyWith(fontSize: 11),
            ),
          ),
        ],
        if (tokenCount != null && tokenCount! > 0) ...<Widget>[
          const SizedBox(width: DuskSpacing.space2),
          Text(
            '↓$tokenCount',
            style: DuskTypography.mono(colors.textMuted).copyWith(fontSize: 11),
          ),
        ],
        if (isStreaming) ...<Widget>[
          const SizedBox(width: DuskSpacing.space2),
          SizedBox(
            width: 10,
            height: 10,
            child: CircularProgressIndicator(
              strokeWidth: 1.6,
              color: colors.brandPrimary,
            ),
          ),
        ],
      ],
    );
  }
}

class _ReasoningPanel extends StatelessWidget {
  const _ReasoningPanel({
    required this.msgId,
    required this.reasoning,
    required this.expanded,
    required this.isStreaming,
    this.thoughtColor,
    required this.onToggle,
  });

  final String msgId;
  final String reasoning;
  final bool expanded;
  final bool isStreaming;
  final Color? thoughtColor;
  final VoidCallback onToggle;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final fg = thoughtColor ?? colors.textSecondary;

    return DecoratedBox(
      decoration: ShapeDecoration(
        color: colors.surfaceBase,
        shape: DuskRadius.squircle(
          DuskRadius.sm,
          side: BorderSide(color: colors.borderSubtle),
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          InkWell(
            key: Key('reasoning_toggle_$msgId'),
            borderRadius: BorderRadius.circular(DuskRadius.sm),
            onTap: onToggle,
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
                    color: colors.textMuted,
                  ),
                  const SizedBox(width: DuskSpacing.space1),
                  Text(
                    isStreaming ? '思考中…' : '思考过程',
                    style: DuskTypography.caption(colors.textSecondary),
                  ),
                  const Spacer(),
                  Icon(
                    expanded
                        ? Icons.expand_less_rounded
                        : Icons.expand_more_rounded,
                    size: 16,
                    color: colors.textMuted,
                  ),
                ],
              ),
            ),
          ),
          if (expanded) ...<Widget>[
            Divider(height: 1, color: colors.borderSubtle),
            Padding(
              padding: const EdgeInsets.all(DuskSpacing.space3),
              child: Text(
                reasoning,
                key: Key('reasoning_body_$msgId'),
                style: DuskTypography.bodyCompact(fg),
              ),
            ),
          ],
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
