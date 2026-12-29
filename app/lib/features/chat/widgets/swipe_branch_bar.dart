import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:flutter/material.dart';

/// Display density for [SwipeBranchBar] so chat bubbles stay airy and never
/// wrap a lone destructive icon onto a second row.
enum MessageActionBarMode {
  /// Historical message with multiple swipes or sibling branches:
  /// only compact pager pill(s) + subtle `⋯` overflow menu.
  minimal,

  /// Latest active assistant reply:
  /// compact pager pill(s) + regenerate + copy + `⋯` overflow menu.
  compact,

  /// User tapped/long-pressed a bubble to expand full single-row actions:
  /// compact pager pill(s) + regenerate (if any) + copy + edit + fork + `⋯` (delete).
  expanded,
}

/// Lightweight, single-row, zero-blur action footer for chat messages.
///
/// Strictly enforces:
/// - Zero `BackdropFilter` nodes inside scrollable lists (`AGENTS.md` §4.2).
/// - Destructive delete action is tucked inside the `⋯` overflow menu rather
///   than permanently lit in red on every message bubble.
/// - Single horizontal row (`SingleChildScrollView`) that never wraps icons
///   onto an orphaned second line on narrow mobile viewports.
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
    this.mode = MessageActionBarMode.compact,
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
  final MessageActionBarMode mode;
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

    final showRegenInline =
        mode != MessageActionBarMode.minimal &&
        canRegenerate &&
        onRegenerate != null;
    final showCopyInline =
        mode != MessageActionBarMode.minimal && onCopy != null;
    final showEditInline =
        mode == MessageActionBarMode.expanded && onEdit != null;
    final showForkInline =
        mode == MessageActionBarMode.expanded && onForkFromHere != null;

    final overflowEntries = <PopupMenuEntry<String>>[];
    if (!showRegenInline && canRegenerate && onRegenerate != null) {
      overflowEntries.add(
        PopupMenuItem<String>(
          key: Key('msg_regen_$msgId'),
          value: 'regen',
          enabled: !disabled,
          child: _OverflowItemRow(
            icon: Icons.refresh_rounded,
            label: regenerateTooltip,
            color: colors.textPrimary,
          ),
        ),
      );
    }
    if (!showCopyInline && onCopy != null) {
      overflowEntries.add(
        PopupMenuItem<String>(
          key: Key('msg_copy_$msgId'),
          value: 'copy',
          child: _OverflowItemRow(
            icon: Icons.copy_rounded,
            label: '复制消息',
            color: colors.textPrimary,
          ),
        ),
      );
    }
    if (!showEditInline && onEdit != null) {
      overflowEntries.add(
        PopupMenuItem<String>(
          key: Key('msg_edit_$msgId'),
          value: 'edit',
          enabled: !disabled,
          child: _OverflowItemRow(
            icon: Icons.edit_outlined,
            label: '编辑消息',
            color: colors.textPrimary,
          ),
        ),
      );
    }
    if (!showForkInline && onForkFromHere != null) {
      overflowEntries.add(
        PopupMenuItem<String>(
          key: Key('msg_fork_$msgId'),
          value: 'fork',
          enabled: !disabled,
          child: _OverflowItemRow(
            icon: Icons.call_split_rounded,
            label: '从此分支',
            color: colors.textPrimary,
          ),
        ),
      );
    }
    if (onDelete != null) {
      if (overflowEntries.isNotEmpty) {
        overflowEntries.add(const PopupMenuDivider(height: 8));
      }
      overflowEntries.add(
        PopupMenuItem<String>(
          key: Key('msg_delete_$msgId'),
          value: 'delete',
          enabled: !disabled,
          child: _OverflowItemRow(
            icon: Icons.delete_outline_rounded,
            label: '删除消息',
            color: colors.semanticDanger,
          ),
        ),
      );
    }

    final hasSwipePager = swipeCount > 1 && onSwitchSwipe != null;
    final hasBranchPager =
        siblingBranches.length > 1 &&
        activeBranchIdx >= 0 &&
        onSwitchBranch != null;

    return SingleChildScrollView(
      scrollDirection: Axis.horizontal,
      physics: const ClampingScrollPhysics(),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.center,
        children: <Widget>[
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
            const SizedBox(width: DuskSpacing.space2),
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
              canNext:
                  !disabled && activeBranchIdx < siblingBranches.length - 1,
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
            const SizedBox(width: DuskSpacing.space2),
          ],
          if (showRegenInline)
            _CompactActionIcon(
              key: Key('msg_regen_$msgId'),
              icon: Icons.refresh_rounded,
              tooltip: regenerateTooltip,
              onPressed: disabled ? null : onRegenerate,
            ),
          if (showCopyInline)
            _CompactActionIcon(
              key: Key('msg_copy_$msgId'),
              icon: Icons.copy_rounded,
              tooltip: '复制消息',
              onPressed: onCopy,
            ),
          if (showEditInline)
            _CompactActionIcon(
              key: Key('msg_edit_$msgId'),
              icon: Icons.edit_outlined,
              tooltip: '编辑消息',
              onPressed: disabled ? null : onEdit,
            ),
          if (showForkInline)
            _CompactActionIcon(
              key: Key('msg_fork_$msgId'),
              icon: Icons.call_split_rounded,
              tooltip: '从此分支',
              onPressed: disabled ? null : onForkFromHere,
            ),
          if (overflowEntries.isNotEmpty)
            PopupMenuButton<String>(
              key: Key('msg_more_$msgId'),
              tooltip: '更多消息操作',
              padding: EdgeInsets.zero,
              color: colors.surfaceElevated1,
              shape: DuskRadius.squircle(
                DuskRadius.md,
                side: BorderSide(color: colors.borderStrong),
              ),
              onSelected: (value) {
                switch (value) {
                  case 'regen':
                    onRegenerate?.call();
                  case 'copy':
                    onCopy?.call();
                  case 'edit':
                    onEdit?.call();
                  case 'fork':
                    onForkFromHere?.call();
                  case 'delete':
                    onDelete?.call();
                }
              },
              itemBuilder: (_) => overflowEntries,
              child: SizedBox(
                width: DuskSpacing.minTouchTarget,
                height: DuskSpacing.minTouchTarget,
                child: Center(
                  child: Icon(
                    Icons.more_horiz_rounded,
                    size: 16,
                    color: colors.textMuted,
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class _OverflowItemRow extends StatelessWidget {
  const _OverflowItemRow({
    required this.icon,
    required this.label,
    required this.color,
  });

  final IconData icon;
  final String label;
  final Color color;

  @override
  Widget build(BuildContext context) {
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        Icon(icon, size: 17, color: color),
        const SizedBox(width: DuskSpacing.space2),
        Text(label, style: DuskTypography.bodyCompact(color)),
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
        color: colors.surfaceElevated2.withValues(alpha: 0.72),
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
    required this.onPressed,
    this.width = DuskSpacing.minTouchTarget,
    this.height = DuskSpacing.minTouchTarget,
    this.iconSize = 16,
  });

  final IconData icon;
  final String tooltip;
  final VoidCallback? onPressed;
  final double width;
  final double height;
  final double iconSize;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final effectiveColor =
        onPressed == null
            ? colors.textMuted.withValues(alpha: 0.45)
            : colors.textMuted;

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
