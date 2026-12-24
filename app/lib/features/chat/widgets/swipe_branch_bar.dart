import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:flutter/material.dart';

/// Compact zero-blur pill action strip below a chat message bubble.
///
/// Provides direct access to Swipe switching (`< 2 / 4 >`), sibling branch
/// switching, regeneration, branching from this node, editing, and soft delete
/// while strictly preserving 44dp minimum touch targets and zero
/// `BackdropFilter` nodes inside scrollable lists.
class SwipeBranchBar extends StatelessWidget {
  const SwipeBranchBar({
    super.key,
    required this.msgId,
    required this.activeSwipe,
    required this.swipeCount,
    required this.siblingBranches,
    required this.canRegenerate,
    required this.regenerateTooltip,
    required this.disabled,
    this.onSwitchSwipe,
    this.onSwitchBranch,
    this.onRegenerate,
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
  final bool disabled;
  final ValueChanged<int>? onSwitchSwipe;
  final ValueChanged<String>? onSwitchBranch;
  final VoidCallback? onRegenerate;
  final VoidCallback? onForkFromHere;
  final VoidCallback? onCopy;
  final VoidCallback? onEdit;
  final VoidCallback? onDelete;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final activeBranchIdx = siblingBranches.indexWhere((b) => b.isActive);

    return Wrap(
      spacing: DuskSpacing.space1,
      runSpacing: DuskSpacing.space1,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: <Widget>[
        if (swipeCount > 1 && onSwitchSwipe != null)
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
        if (siblingBranches.length > 1 &&
            activeBranchIdx >= 0 &&
            onSwitchBranch != null)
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
        if (canRegenerate && onRegenerate != null)
          _CompactActionIcon(
            key: Key('msg_regen_$msgId'),
            icon: Icons.refresh_rounded,
            tooltip: regenerateTooltip,
            onPressed: disabled ? null : onRegenerate,
          ),
        if (onForkFromHere != null)
          _CompactActionIcon(
            key: Key('msg_fork_$msgId'),
            icon: Icons.call_split_rounded,
            tooltip: '从此分支',
            onPressed: disabled ? null : onForkFromHere,
          ),
        if (onCopy != null)
          _CompactActionIcon(
            key: Key('msg_copy_$msgId'),
            icon: Icons.copy_rounded,
            tooltip: '复制消息',
            onPressed: onCopy,
          ),
        if (onEdit != null)
          _CompactActionIcon(
            key: Key('msg_edit_$msgId'),
            icon: Icons.edit_outlined,
            tooltip: '编辑消息',
            onPressed: disabled ? null : onEdit,
          ),
        if (onDelete != null)
          _CompactActionIcon(
            key: Key('msg_delete_$msgId'),
            icon: Icons.delete_outline_rounded,
            tooltip: '删除消息',
            foregroundColor: colors.semanticDanger,
            onPressed: disabled ? null : onDelete,
          ),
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
    return DecoratedBox(
      decoration: ShapeDecoration(
        color: colors.surfaceElevated2,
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
            onPressed: canPrev ? onPrev : null,
          ),
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: DuskSpacing.space1),
            child: Text(
              label,
              key: counterKey,
              style: DuskTypography.mono(colors.textSecondary),
            ),
          ),
          _CompactActionIcon(
            key: nextKey,
            icon: Icons.chevron_right_rounded,
            tooltip: nextTooltip,
            onPressed: canNext ? onNext : null,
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
    required this.onPressed,
    this.foregroundColor,
  });

  final IconData icon;
  final String tooltip;
  final VoidCallback? onPressed;
  final Color? foregroundColor;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final effectiveColor =
        onPressed == null
            ? colors.textMuted
            : (foregroundColor ?? colors.textSecondary);

    return Tooltip(
      message: tooltip,
      child: Material(
        type: MaterialType.transparency,
        shape: const StadiumBorder(),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          customBorder: const StadiumBorder(),
          onTap: onPressed,
          child: ConstrainedBox(
            constraints: const BoxConstraints(
              minWidth: DuskSpacing.minTouchTarget,
              minHeight: DuskSpacing.minTouchTarget,
            ),
            child: Center(child: Icon(icon, size: 18, color: effectiveColor)),
          ),
        ),
      ),
    );
  }
}
