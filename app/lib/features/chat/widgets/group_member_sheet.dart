import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/group_chat_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_option_pill.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/features/gallery/gallery_screen.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Bottom sheet managing group members: drag-to-reorder speaking order,
/// per-member talkativeness (shown as a percentage), mute / enable toggles,
/// "allow consecutive replies", and the scheduling mode.
///
/// Never wraps list items in blur nodes; it is a fixed overlay surface.
class GroupMemberSheet extends ConsumerStatefulWidget {
  const GroupMemberSheet({super.key, required this.groupId});

  final String groupId;

  @override
  ConsumerState<GroupMemberSheet> createState() => _GroupMemberSheetState();
}

class _GroupMemberSheetState extends ConsumerState<GroupMemberSheet> {
  final Map<String, double> _talkativenessDraft = <String, double>{};

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final sessionAsync = ref.watch(groupChatSessionProvider(widget.groupId));
    final session = switch (sessionAsync) {
      AsyncData(:final value) => value,
      _ => null,
    };
    final characters = switch (ref.watch(galleryProvider)) {
      AsyncData(:final value) => <String, CharacterSummaryDto>{
        for (final c in value) c.id: c,
      },
      _ => const <String, CharacterSummaryDto>{},
    };

    if (session == null) {
      return DuskGlassSurface(
        tier: GlassTier.heavy,
        borderRadius: DuskRadius.xl,
        padding: EdgeInsets.zero,
        child: SafeArea(
          top: false,
          child: Padding(
            padding: const EdgeInsets.all(DuskSpacing.space5),
            child: Center(
              child: CircularProgressIndicator(color: colors.brandPrimary),
            ),
          ),
        ),
      );
    }

    final notifier = ref.read(
      groupChatSessionProvider(widget.groupId).notifier,
    );
    final members = session.orderedMembers;
    final maxSheetHeight = MediaQuery.sizeOf(context).height * 0.86;

    return ConstrainedBox(
      constraints: BoxConstraints(maxHeight: maxSheetHeight),
      child: DuskGlassSurface(
        tier: GlassTier.heavy,
        borderRadius: DuskRadius.xl,
        padding: EdgeInsets.zero,
        child: Material(
          type: MaterialType.transparency,
          child: SafeArea(
            top: false,
            child: SingleChildScrollView(
              padding: const EdgeInsets.fromLTRB(
                DuskSpacing.space4,
                DuskSpacing.space3,
                DuskSpacing.space4,
                DuskSpacing.space4,
              ),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: <Widget>[
                  Center(
                    child: Container(
                      width: 36,
                      height: 4,
                      margin: const EdgeInsets.only(bottom: DuskSpacing.space3),
                      decoration: ShapeDecoration(
                        color: colors.borderStrong,
                        shape: DuskRadius.pillShape(),
                      ),
                    ),
                  ),
                  Text(
                    '群成员与发言设置',
                    style: DuskTypography.title(colors.textPrimary),
                  ),
                  const SizedBox(height: DuskSpacing.space1),
                  Text(
                    '拖动可调整发言顺序；发言倾向越高，越容易被自动点名。',
                    style: DuskTypography.caption(colors.textSecondary),
                  ),
                  const SizedBox(height: DuskSpacing.space3),
                  ConstrainedBox(
                    constraints: const BoxConstraints(maxHeight: 340),
                    child: ReorderableListView.builder(
                      key: const Key('group_member_reorder_list'),
                      shrinkWrap: true,
                      itemCount: members.length,
                      onReorderItem: (oldIndex, newIndex) {
                        final next = <String>[
                          for (final m in members) m.characterId,
                        ];
                        final moved = next.removeAt(oldIndex);
                        next.insert(newIndex.clamp(0, next.length), moved);
                        notifier.reorderMembers(next);
                      },
                      itemBuilder: (context, index) {
                        final member = members[index];
                        final character = characters[member.characterId];
                        final name =
                            character?.name.trim().isNotEmpty == true
                                ? character!.name.trim()
                                : member.characterId;
                        final draft = _talkativenessDraft[member.characterId];
                        final value = draft ?? member.talkativeness;
                        return Padding(
                          key: ValueKey<String>(
                            'group_member_${member.characterId}',
                          ),
                          padding: const EdgeInsets.only(
                            bottom: DuskSpacing.space2,
                          ),
                          child: SquircleCard(
                            borderRadius: DuskRadius.md,
                            padding: const EdgeInsets.all(DuskSpacing.space3),
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.stretch,
                              children: <Widget>[
                                Row(
                                  children: <Widget>[
                                    ReorderableDragStartListener(
                                      index: index,
                                      child: Icon(
                                        Icons.drag_handle_rounded,
                                        color: colors.textMuted,
                                      ),
                                    ),
                                    const SizedBox(width: DuskSpacing.space2),
                                    ClipPath(
                                      clipper: DuskRadius.clipper(
                                        DuskRadius.squircle(DuskRadius.sm),
                                      ),
                                      child: SizedBox(
                                        width: 32,
                                        height: 32,
                                        child: CharacterAvatarView(
                                          name: name,
                                          avatarBlob: character?.avatarBlob,
                                        ),
                                      ),
                                    ),
                                    const SizedBox(width: DuskSpacing.space2),
                                    Expanded(
                                      child: Text(
                                        name,
                                        maxLines: 1,
                                        overflow: TextOverflow.ellipsis,
                                        style: DuskTypography.subtitle(
                                          colors.textPrimary,
                                        ),
                                      ),
                                    ),
                                    IconButton(
                                      key: Key(
                                        'group_member_mute_${member.characterId}',
                                      ),
                                      tooltip: member.muted ? '取消静音' : '静音',
                                      constraints: const BoxConstraints(
                                        minWidth: DuskSpacing.minTouchTarget,
                                        minHeight: DuskSpacing.minTouchTarget,
                                      ),
                                      onPressed:
                                          () => notifier.setMemberMuted(
                                            member.characterId,
                                            !member.muted,
                                          ),
                                      icon: Icon(
                                        member.muted
                                            ? Icons.volume_off_rounded
                                            : Icons.volume_up_rounded,
                                        color:
                                            member.muted
                                                ? colors.semanticWarning
                                                : colors.textSecondary,
                                      ),
                                    ),
                                    Switch(
                                      key: Key(
                                        'group_member_enable_${member.characterId}',
                                      ),
                                      value: member.enabled,
                                      onChanged:
                                          (next) => notifier.setMemberEnabled(
                                            member.characterId,
                                            next,
                                          ),
                                    ),
                                  ],
                                ),
                                Row(
                                  children: <Widget>[
                                    Text(
                                      '发言倾向',
                                      style: DuskTypography.caption(
                                        colors.textSecondary,
                                      ),
                                    ),
                                    const SizedBox(width: DuskSpacing.space2),
                                    Expanded(
                                      child: Slider(
                                        key: Key(
                                          'group_member_talkativeness_${member.characterId}',
                                        ),
                                        value: value.clamp(0.0, 1.0),
                                        min: 0,
                                        max: 1,
                                        divisions: 20,
                                        label: '${(value * 100).round()}%',
                                        onChanged: (next) {
                                          setState(() {
                                            _talkativenessDraft[member
                                                    .characterId] =
                                                next;
                                          });
                                        },
                                        onChangeEnd: (next) {
                                          setState(() {
                                            _talkativenessDraft.remove(
                                              member.characterId,
                                            );
                                          });
                                          notifier.setMemberTalkativeness(
                                            member.characterId,
                                            next,
                                          );
                                        },
                                      ),
                                    ),
                                    const SizedBox(width: DuskSpacing.space2),
                                    Text(
                                      '${(value * 100).round()}%',
                                      key: Key(
                                        'group_member_talkativeness_value_${member.characterId}',
                                      ),
                                      style: DuskTypography.caption(
                                        colors.textPrimary,
                                      ),
                                    ),
                                  ],
                                ),
                              ],
                            ),
                          ),
                        );
                      },
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space2),
                  SwitchListTile(
                    key: const Key('group_allow_self_response_switch'),
                    contentPadding: EdgeInsets.zero,
                    title: Text(
                      '允许连续发言',
                      style: DuskTypography.subtitle(colors.textPrimary),
                    ),
                    subtitle: Text(
                      '开启后，同一位角色可以连续回复。',
                      style: DuskTypography.caption(colors.textSecondary),
                    ),
                    value: session.meta.allowSelfResponse,
                    onChanged: notifier.setAllowSelfResponse,
                  ),
                  const SizedBox(height: DuskSpacing.space2),
                  Text(
                    '调度方式',
                    style: DuskTypography.caption(colors.textSecondary),
                  ),
                  const SizedBox(height: DuskSpacing.space2),
                  Wrap(
                    spacing: DuskSpacing.space2,
                    runSpacing: DuskSpacing.space2,
                    children: <Widget>[
                      DuskOptionPill(
                        key: const Key('group_strategy_natural'),
                        label: '自然触发',
                        selected:
                            session.meta.activationStrategy ==
                            GroupActivationStrategyDto.natural,
                        onTap:
                            () => notifier.setActivationStrategy(
                              GroupActivationStrategyDto.natural,
                            ),
                      ),
                      DuskOptionPill(
                        key: const Key('group_strategy_list'),
                        label: '列表轮询',
                        selected:
                            session.meta.activationStrategy ==
                            GroupActivationStrategyDto.list,
                        onTap:
                            () => notifier.setActivationStrategy(
                              GroupActivationStrategyDto.list,
                            ),
                      ),
                      DuskOptionPill(
                        key: const Key('group_strategy_manual'),
                        label: '手动点名',
                        selected:
                            session.meta.activationStrategy ==
                            GroupActivationStrategyDto.manual,
                        onTap:
                            () => notifier.setActivationStrategy(
                              GroupActivationStrategyDto.manual,
                            ),
                      ),
                    ],
                  ),
                  const SizedBox(height: DuskSpacing.space2),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
