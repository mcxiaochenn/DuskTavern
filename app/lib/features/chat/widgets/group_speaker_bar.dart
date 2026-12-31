import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/features/gallery/gallery_screen.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';

/// Lightweight capsule bar floating above the composer dock on the group stage.
///
/// Shows every present (non-disabled) member as a tappable avatar chip that
/// immediately calls that character to speak, marks muted members, and offers
/// a "next speaker" shortcut in natural / list modes (turning into a stop
/// button while a turn is streaming).
///
/// Performance guardrail: this bar is the third and last frosted surface on
/// the stage (top bar + speaker bar + composer dock = 3 active blur layers);
/// under `GlassQuality.lowOverhead` it renders no blur node at all.
class GroupSpeakerBar extends StatelessWidget {
  const GroupSpeakerBar({
    super.key,
    required this.members,
    required this.characters,
    required this.quality,
    required this.isStreaming,
    required this.canAutoSchedule,
    required this.onCallSpeaker,
    required this.onNextSpeaker,
    required this.onStop,
    this.activeSpeakerId,
  });

  /// Present members (already filtered to `enabled == true`).
  final List<GroupMemberDto> members;

  /// Character summaries keyed by ID for names and avatars.
  final Map<String, CharacterSummaryDto> characters;

  final GlassQuality quality;
  final bool isStreaming;
  final bool canAutoSchedule;
  final ValueChanged<String> onCallSpeaker;
  final VoidCallback onNextSpeaker;
  final VoidCallback onStop;
  final String? activeSpeakerId;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);

    return Padding(
      padding: const EdgeInsets.fromLTRB(
        DuskSpacing.pagePaddingHorizontal,
        0,
        DuskSpacing.pagePaddingHorizontal,
        DuskSpacing.space2,
      ),
      child: Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(
            maxWidth: DuskSpacing.maxReadingWidth,
          ),
          child: Container(
            key: const Key('group_speaker_bar'),
            decoration: ShapeDecoration(
              color: colors.surfaceElevated1.withValues(alpha: 0.92),
              shape: DuskRadius.pillShape(
                side: BorderSide(color: colors.borderSubtle),
              ),
            ),
            padding: const EdgeInsets.symmetric(
              horizontal: DuskSpacing.space2,
              vertical: DuskSpacing.space1,
            ),
            child: Row(
              children: <Widget>[
                Expanded(
                  child:
                      members.isEmpty
                          ? Padding(
                            padding: const EdgeInsets.symmetric(
                              horizontal: DuskSpacing.space2,
                            ),
                            child: Text(
                              '暂无在场角色，请在成员管理中启用成员',
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: DuskTypography.caption(
                                colors.textSecondary,
                              ),
                            ),
                          )
                          : SingleChildScrollView(
                            scrollDirection: Axis.horizontal,
                            child: Row(
                              children: <Widget>[
                                for (final member in members)
                                  Padding(
                                    padding: const EdgeInsets.only(
                                      right: DuskSpacing.space1,
                                    ),
                                    child: _SpeakerChip(
                                      member: member,
                                      character: characters[member.characterId],
                                      enabled: !isStreaming,
                                      isActive:
                                          activeSpeakerId != null &&
                                          activeSpeakerId == member.characterId,
                                      onTap:
                                          () =>
                                              onCallSpeaker(member.characterId),
                                    ),
                                  ),
                              ],
                            ),
                          ),
                ),
                const SizedBox(width: DuskSpacing.space2),
                if (isStreaming)
                  Padding(
                    key: const Key('group_streaming_indicator'),
                    padding: const EdgeInsets.symmetric(
                      horizontal: DuskSpacing.space2,
                    ),
                    child: Text(
                      '发言中…',
                      style: DuskTypography.caption(colors.brandPrimary),
                    ),
                  )
                else if (canAutoSchedule)
                  DuskPillButton(
                    key: const Key('group_next_speaker_button'),
                    label: '下一位发言',
                    icon: Icons.play_arrow_rounded,
                    variant: DuskPillButtonVariant.subtle,
                    padding: const EdgeInsets.symmetric(
                      horizontal: DuskSpacing.space3,
                      vertical: DuskSpacing.space1,
                    ),
                    onPressed: onNextSpeaker,
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _SpeakerChip extends StatelessWidget {
  const _SpeakerChip({
    required this.member,
    required this.character,
    required this.enabled,
    required this.isActive,
    required this.onTap,
  });

  final GroupMemberDto member;
  final CharacterSummaryDto? character;
  final bool enabled;
  final bool isActive;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final name =
        character?.name.trim().isNotEmpty == true
            ? character!.name.trim()
            : member.characterId;
    final background =
        isActive
            ? Color.alphaBlend(colors.brandTintSubtle, colors.surfaceElevated2)
            : Colors.transparent;
    final borderColor = isActive ? colors.brandPrimary : colors.borderSubtle;
    final foreground = enabled ? colors.textPrimary : colors.textMuted;

    return Tooltip(
      message: member.muted ? '$name（已静音，点名后仍可发言）' : '点名 $name 发言',
      child: Material(
        color: background,
        shape: DuskRadius.pillShape(side: BorderSide(color: borderColor)),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          key: Key('group_speaker_chip_${member.characterId}'),
          customBorder: DuskRadius.pillShape(),
          onTap: enabled ? onTap : null,
          child: ConstrainedBox(
            constraints: const BoxConstraints(
              minHeight: DuskSpacing.minTouchTarget,
            ),
            child: Padding(
              padding: const EdgeInsets.symmetric(
                horizontal: DuskSpacing.space2,
              ),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: <Widget>[
                  ClipPath(
                    clipper: DuskRadius.clipper(
                      DuskRadius.squircle(DuskRadius.sm),
                    ),
                    child: SizedBox(
                      width: 26,
                      height: 26,
                      child: CharacterAvatarView(
                        name: name,
                        avatarBlob: character?.avatarBlob,
                      ),
                    ),
                  ),
                  const SizedBox(width: DuskSpacing.space1),
                  ConstrainedBox(
                    constraints: const BoxConstraints(maxWidth: 96),
                    child: Text(
                      name,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: DuskTypography.caption(foreground),
                    ),
                  ),
                  if (member.muted) ...<Widget>[
                    const SizedBox(width: DuskSpacing.space1),
                    Icon(
                      Icons.volume_off_rounded,
                      size: 14,
                      color: colors.semanticWarning,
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
