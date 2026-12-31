import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_menu.dart';
import 'package:flutter/material.dart';

/// Display density for [SwipeBranchBar].
enum MessageActionBarMode {
  /// Compact pager pill(s) + overflow menu.
  minimal,

  /// Default external action row beneath chat bubbles:
  /// - AI: copy, regenerate (when available), pager pill(s), `⋯` overflow,
  ///   plus right-aligned token count.
  /// - User: right-aligned copy, retry (when available), edit, `⋯` overflow.
  compact,

  /// Expanded inline row showing all non-destructive actions inline.
  expanded,
}

/// Formats raw token counts into compact readable labels (`215 tokens`,
/// `1.4k tokens`, `83k tokens`).
String formatCompactTokenCount(int count) {
  if (count < 1000) {
    return '$count tokens';
  }
  final thousands = count / 1000.0;
  final fixed = thousands.toStringAsFixed(1);
  final trimmed =
      fixed.endsWith('.0') ? fixed.substring(0, fixed.length - 2) : fixed;
  return '${trimmed}k tokens';
}

/// Lightweight, single-row, zero-blur external action footer rendered below
/// each chat message bubble.
///
/// Strictly enforces:
/// - Zero `BackdropFilter` nodes inside scrollable lists (`AGENTS.md` §4.2).
/// - Destructive delete action is tucked inside the `⋯` Dusklight Glass menu
///   rather than permanently lit in red on every message.
/// - All primary icon actions keep `44×44` tap targets (`DESIGN_SYSTEM.md` §7)
///   while staying visually airy outside the message card.
class SwipeBranchBar extends StatelessWidget {
  const SwipeBranchBar({
    super.key,
    required this.msgId,
    required this.activeSwipe,
    required this.swipeCount,
    required this.siblingBranches,
    this.canRegenerate = false,
    this.regenerateTooltip = '重新生成',
    this.canContinue = false,
    this.isHidden = false,
    this.disabled = false,
    this.isUser = false,
    this.tokenCount,
    this.mode = MessageActionBarMode.compact,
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
  final int activeSwipe;
  final int swipeCount;
  final List<ChatBranchOption> siblingBranches;
  final bool canRegenerate;
  final String regenerateTooltip;
  final bool canContinue;
  final bool isHidden;
  final bool disabled;
  final bool isUser;
  final int? tokenCount;
  final MessageActionBarMode mode;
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
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final hasBg = DuskUiStyleTheme.of(context).hasBackgroundImage;
    final isLight = Theme.of(context).brightness == Brightness.light;
    final activeBranchIdx = siblingBranches.indexWhere((b) => b.isActive);

    final iconColor =
        hasBg
            ? colors.textPrimary.withValues(alpha: isLight ? 0.72 : 0.78)
            : colors.textSecondary;
    final tokenColor =
        hasBg
            ? colors.textPrimary.withValues(alpha: isLight ? 0.64 : 0.72)
            : colors.textMuted;

    final showCopyInline =
        mode != MessageActionBarMode.minimal && onCopy != null;
    final showRegenInline =
        mode != MessageActionBarMode.minimal &&
        canRegenerate &&
        onRegenerate != null;
    final showEditInline =
        (isUser || mode == MessageActionBarMode.expanded) &&
        mode != MessageActionBarMode.minimal &&
        onEdit != null;
    final showForkInline =
        mode == MessageActionBarMode.expanded && onForkFromHere != null;

    final overflowItems = <DuskMenuItem<String>>[];
    if (!showCopyInline && onCopy != null) {
      overflowItems.add(
        DuskMenuItem<String>(
          value: 'copy',
          label: '复制消息',
          icon: Icons.copy_rounded,
          itemKey: Key('msg_copy_$msgId'),
        ),
      );
    }
    if (!showRegenInline &&
        canRegenerate &&
        onRegenerate != null &&
        !disabled) {
      overflowItems.add(
        DuskMenuItem<String>(
          value: 'regen',
          label: regenerateTooltip,
          icon: Icons.refresh_rounded,
          itemKey: Key('msg_regen_$msgId'),
        ),
      );
    }
    if (canContinue && onContinue != null && !disabled) {
      overflowItems.add(
        DuskMenuItem<String>(
          value: 'continue',
          label: '续写回复',
          icon: Icons.fast_forward_rounded,
          itemKey: Key('msg_continue_$msgId'),
        ),
      );
    }
    if (!showEditInline && onEdit != null && !disabled) {
      overflowItems.add(
        DuskMenuItem<String>(
          value: 'edit',
          label: '编辑消息',
          icon: Icons.edit_outlined,
          itemKey: Key('msg_edit_$msgId'),
        ),
      );
    }
    if (!showForkInline && onForkFromHere != null && !disabled) {
      overflowItems.add(
        DuskMenuItem<String>(
          value: 'fork',
          label: '从此分支',
          icon: Icons.call_split_rounded,
          itemKey: Key('msg_fork_$msgId'),
        ),
      );
    }
    if (onToggleHidden != null && !disabled) {
      overflowItems.add(
        DuskMenuItem<String>(
          value: 'toggle_hidden',
          label: isHidden ? '恢复参与上下文' : '隐藏此楼层',
          icon:
              isHidden
                  ? Icons.visibility_outlined
                  : Icons.visibility_off_outlined,
          itemKey: Key('msg_hide_$msgId'),
        ),
      );
    }
    if (onDelete != null && !disabled) {
      overflowItems.add(
        DuskMenuItem<String>(
          value: 'delete',
          label: '删除消息',
          icon: Icons.delete_outline_rounded,
          isDanger: true,
          dividerBefore: overflowItems.isNotEmpty,
          itemKey: Key('msg_delete_$msgId'),
        ),
      );
    }

    final hasSwipePager = swipeCount > 1 && onSwitchSwipe != null;
    final hasBranchPager =
        siblingBranches.length > 1 &&
        activeBranchIdx >= 0 &&
        onSwitchBranch != null;

    final actionItems = <Widget>[
      if (hasSwipePager) ...<Widget>[
        _PagerPill(
          prevKey: Key('swipe_prev_$msgId'),
          counterKey: Key('swipe_counter_$msgId'),
          nextKey: Key('swipe_next_$msgId'),
          label: '${activeSwipe + 1} / $swipeCount',
          prevTooltip: '上一个候选回复',
          nextTooltip: '下一个候选回复',
          canPrev: !disabled && activeSwipe > 0,
          canNext: !disabled && activeSwipe < swipeCount - 1,
          onPrev: () => onSwitchSwipe!(activeSwipe - 1),
          onNext: () => onSwitchSwipe!(activeSwipe + 1),
        ),
        const SizedBox(width: DuskSpacing.space1),
      ],
      if (hasBranchPager) ...<Widget>[
        _PagerPill(
          prevKey: Key('branch_prev_$msgId'),
          counterKey: Key('branch_counter_$msgId'),
          nextKey: Key('branch_next_$msgId'),
          label: '分支 ${activeBranchIdx + 1} / ${siblingBranches.length}',
          prevTooltip: '切换到上一个分支',
          nextTooltip: '切换到下一个分支',
          canPrev: !disabled && activeBranchIdx > 0,
          canNext: !disabled && activeBranchIdx < siblingBranches.length - 1,
          onPrev:
              () => onSwitchBranch!(
                siblingBranches[activeBranchIdx - 1].leafMsgId,
              ),
          onNext:
              () => onSwitchBranch!(
                siblingBranches[activeBranchIdx + 1].leafMsgId,
              ),
          accentBorder: colors.brandSecondary,
        ),
        const SizedBox(width: DuskSpacing.space1),
      ],
      if (showCopyInline)
        _CompactActionIcon(
          key: Key('msg_copy_$msgId'),
          icon: Icons.copy_rounded,
          tooltip: '复制消息',
          color: iconColor,
          onPressed: onCopy,
        ),
      if (showRegenInline)
        _CompactActionIcon(
          key: Key('msg_regen_$msgId'),
          icon: Icons.refresh_rounded,
          tooltip: regenerateTooltip,
          color: iconColor,
          onPressed: disabled ? null : onRegenerate,
        ),
      if (showEditInline)
        _CompactActionIcon(
          key: Key('msg_edit_$msgId'),
          icon: Icons.edit_outlined,
          tooltip: '编辑消息',
          color: iconColor,
          onPressed: disabled ? null : onEdit,
        ),
      if (showForkInline)
        _CompactActionIcon(
          key: Key('msg_fork_$msgId'),
          icon: Icons.call_split_rounded,
          tooltip: '从此分支',
          color: iconColor,
          onPressed: disabled ? null : onForkFromHere,
        ),
      if (overflowItems.isNotEmpty)
        DuskPopupMenuButton<String>(
          key: Key('msg_more_$msgId'),
          tooltip: '更多消息操作',
          enabled: !disabled,
          items: overflowItems,
          onSelected: (value) {
            switch (value) {
              case 'regen':
                onRegenerate?.call();
              case 'continue':
                onContinue?.call();
              case 'copy':
                onCopy?.call();
              case 'edit':
                onEdit?.call();
              case 'fork':
                onForkFromHere?.call();
              case 'toggle_hidden':
                onToggleHidden?.call();
              case 'delete':
                onDelete?.call();
            }
          },
          child: SizedBox(
            width: DuskSpacing.minTouchTarget,
            height: DuskSpacing.minTouchTarget,
            child: Center(
              child: Icon(
                Icons.more_horiz_rounded,
                size: 18,
                color: disabled ? iconColor.withValues(alpha: 0.4) : iconColor,
              ),
            ),
          ),
        ),
    ];

    final showTokenText = !isUser && tokenCount != null && tokenCount! > 0;
    final actionsScrollable = SingleChildScrollView(
      scrollDirection: Axis.horizontal,
      physics: const ClampingScrollPhysics(),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.center,
        children: actionItems,
      ),
    );

    if (isUser) {
      return Align(alignment: Alignment.centerRight, child: actionsScrollable);
    }

    return Row(
      crossAxisAlignment: CrossAxisAlignment.center,
      children: <Widget>[
        Expanded(child: actionsScrollable),
        if (showTokenText) ...<Widget>[
          const SizedBox(width: DuskSpacing.space2),
          Text(
            formatCompactTokenCount(tokenCount!),
            key: Key('msg_tokens_$msgId'),
            style: DuskTypography.caption(tokenColor).copyWith(
              fontSize: 12,
              shadows:
                  hasBg
                      ? <Shadow>[
                        Shadow(
                          color: (isLight ? Colors.white : Colors.black)
                              .withValues(alpha: 0.45),
                          blurRadius: 4,
                        ),
                      ]
                      : null,
            ),
          ),
        ],
      ],
    );
  }
}

class _PagerPill extends StatelessWidget {
  const _PagerPill({
    required this.prevKey,
    required this.counterKey,
    required this.nextKey,
    required this.label,
    required this.prevTooltip,
    required this.nextTooltip,
    required this.canPrev,
    required this.canNext,
    required this.onPrev,
    required this.onNext,
    this.accentBorder,
  });

  final Key prevKey;
  final Key counterKey;
  final Key nextKey;
  final String label;
  final String prevTooltip;
  final String nextTooltip;
  final bool canPrev;
  final bool canNext;
  final VoidCallback onPrev;
  final VoidCallback onNext;
  final Color? accentBorder;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final hasBg = DuskUiStyleTheme.of(context).hasBackgroundImage;
    final fillColor =
        hasBg
            ? colors.surfaceElevated1.withValues(alpha: 0.78)
            : colors.surfaceElevated2.withValues(alpha: 0.78);

    return DecoratedBox(
      decoration: ShapeDecoration(
        color: fillColor,
        shape: DuskRadius.pillShape(
          side: BorderSide(color: accentBorder ?? colors.borderSubtle),
        ),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: <Widget>[
          _CompactActionIcon(
            key: prevKey,
            icon: Icons.chevron_left_rounded,
            tooltip: prevTooltip,
            color: colors.textSecondary,
            onPressed: canPrev ? onPrev : null,
            width: 28,
            height: 28,
            iconSize: 16,
          ),
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 2),
            child: Text(
              label,
              key: counterKey,
              style: DuskTypography.mono(
                colors.textSecondary,
              ).copyWith(fontSize: 11.5),
            ),
          ),
          _CompactActionIcon(
            key: nextKey,
            icon: Icons.chevron_right_rounded,
            tooltip: nextTooltip,
            color: colors.textSecondary,
            onPressed: canNext ? onNext : null,
            width: 28,
            height: 28,
            iconSize: 16,
          ),
        ],
      ),
    );
  }
}

class _CompactActionIcon extends StatelessWidget {
  const _CompactActionIcon({
    super.key,
    required this.icon,
    required this.tooltip,
    required this.color,
    required this.onPressed,
    this.width = DuskSpacing.minTouchTarget,
    this.height = DuskSpacing.minTouchTarget,
    this.iconSize = 17,
  });

  final IconData icon;
  final String tooltip;
  final Color color;
  final VoidCallback? onPressed;
  final double width;
  final double height;
  final double iconSize;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final effectiveColor =
        onPressed == null ? color.withValues(alpha: 0.42) : color;

    return Tooltip(
      message: tooltip,
      child: Material(
        type: MaterialType.transparency,
        shape: const StadiumBorder(),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          customBorder: const StadiumBorder(),
          hoverColor: colors.brandTintSubtle,
          highlightColor: colors.brandTintSubtle,
          onTap: onPressed,
          child: SizedBox(
            width: width,
            height: height,
            child: Center(
              child: Icon(icon, size: iconSize, color: effectiveColor),
            ),
          ),
        ),
      ),
    );
  }
}
