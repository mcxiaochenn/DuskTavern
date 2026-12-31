import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/group_chat_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/features/chat/group_chat_create_sheet.dart';
import 'package:dusk_tavern/features/gallery/gallery_screen.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Top-level chat history list screen (`/chat`).
///
/// Renders zero-blur [SquircleCard] tiles for active single-character chats,
/// respecting mobile floating navigation clearance and routing via `go_router`.
class ChatListScreen extends ConsumerWidget {
  const ChatListScreen({super.key});

  Future<void> _confirmDelete(
    BuildContext context,
    WidgetRef ref,
    ChatSummaryDto chat,
  ) async {
    final colors = DuskThemeColors.of(context);
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (dialogContext) {
        return AlertDialog(
          key: const Key('delete_chat_dialog'),
          backgroundColor: colors.surfaceElevated1,
          shape: DuskRadius.squircle(
            DuskRadius.lg,
            side: BorderSide(color: colors.borderStrong),
          ),
          title: Text('删除会话', style: DuskTypography.title(colors.textPrimary)),
          content: Text(
            '确定删除会话「${chat.title}」吗？删除后将从列表移除。',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          actions: <Widget>[
            DuskPillButton(
              label: '取消',
              variant: DuskPillButtonVariant.subtle,
              onPressed: () => Navigator.of(dialogContext).pop(false),
            ),
            DuskPillButton(
              key: const Key('delete_chat_confirm_button'),
              label: '确认删除',
              variant: DuskPillButtonVariant.danger,
              onPressed: () => Navigator.of(dialogContext).pop(true),
            ),
          ],
        );
      },
    );
    if (confirmed != true || !context.mounted) {
      return;
    }
    try {
      await ref.read(chatListProvider.notifier).deleteChat(chat.id);
      if (context.mounted) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(SnackBar(content: Text('已删除会话「${chat.title}」')));
      }
    } catch (error) {
      logSilentWidgetError(
        ref,
        category: 'chat',
        action: 'delete_chat',
        error: error,
        contextSummary: '删除会话失败',
      );
      if (context.mounted) {
        final msg =
            error is DuskError
                ? formatChatError(error)
                : formatUserFriendlyError(error, fallback: '删除会话失败，请稍后重试。');
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(SnackBar(content: Text('删除失败：$msg')));
      }
    }
  }

  Future<void> _confirmDeleteGroup(
    BuildContext context,
    WidgetRef ref,
    GroupChatSummaryDto group,
  ) async {
    final colors = DuskThemeColors.of(context);
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (dialogContext) {
        return AlertDialog(
          key: const Key('delete_group_chat_dialog'),
          backgroundColor: colors.surfaceElevated1,
          shape: DuskRadius.squircle(
            DuskRadius.lg,
            side: BorderSide(color: colors.borderStrong),
          ),
          title: Text('删除群聊', style: DuskTypography.title(colors.textPrimary)),
          content: Text(
            '确定删除群聊「${group.title}」吗？删除后将从列表移除。',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          actions: <Widget>[
            DuskPillButton(
              label: '取消',
              variant: DuskPillButtonVariant.subtle,
              onPressed: () => Navigator.of(dialogContext).pop(false),
            ),
            DuskPillButton(
              key: const Key('delete_group_chat_confirm_button'),
              label: '确认删除',
              variant: DuskPillButtonVariant.danger,
              onPressed: () => Navigator.of(dialogContext).pop(true),
            ),
          ],
        );
      },
    );
    if (confirmed != true || !context.mounted) {
      return;
    }
    try {
      await ref.read(groupChatListProvider.notifier).deleteGroupChat(group.id);
      if (context.mounted) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(SnackBar(content: Text('已删除群聊「${group.title}」')));
      }
    } catch (error) {
      logSilentWidgetError(
        ref,
        category: 'group_chat',
        action: 'delete_group_chat',
        error: error,
        contextSummary: '删除群聊失败',
      );
      if (context.mounted) {
        final msg =
            error is DuskError
                ? formatGroupChatError(error)
                : formatUserFriendlyError(error, fallback: '删除群聊失败，请稍后重试。');
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(SnackBar(content: Text('删除失败：$msg')));
      }
    }
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final colors = DuskThemeColors.of(context);
    final chatsAsync = ref.watch(chatListProvider);
    final groups = switch (ref.watch(groupChatListProvider)) {
      AsyncData(:final value) => value,
      _ => const <GroupChatSummaryDto>[],
    };
    final characters = switch (ref.watch(galleryProvider)) {
      AsyncData(:final value) => value,
      _ => const <CharacterSummaryDto>[],
    };
    final charById = <String, CharacterSummaryDto>{
      for (final c in characters) c.id: c,
    };

    final bottomPadding =
        MediaQuery.paddingOf(context).bottom +
        DuskSpacing.pagePaddingHorizontal;

    return SafeArea(
      bottom: false,
      child: Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(
            maxWidth: DuskSpacing.maxReadingWidth + 160,
          ),
          child: switch (chatsAsync) {
            AsyncLoading() => Center(
              child: CircularProgressIndicator(color: colors.brandPrimary),
            ),
            AsyncError(:final error) => _ChatListErrorView(
              error: error,
              bottomPadding: bottomPadding,
              onRetry: () => ref.read(chatListProvider.notifier).refresh(),
            ),
            AsyncData(:final value) => ListView(
              padding: EdgeInsets.fromLTRB(
                DuskSpacing.pagePaddingHorizontal,
                DuskSpacing.space4,
                DuskSpacing.pagePaddingHorizontal,
                bottomPadding,
              ),
              children: <Widget>[
                Row(
                  crossAxisAlignment: CrossAxisAlignment.center,
                  children: <Widget>[
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: <Widget>[
                          Text(
                            '对话',
                            style: DuskTypography.display(colors.textPrimary),
                          ),
                          const SizedBox(height: DuskSpacing.space1),
                          Text(
                            '继续你与角色的故事',
                            style: DuskTypography.bodyCompact(
                              colors.textSecondary,
                            ),
                          ),
                        ],
                      ),
                    ),
                    const SizedBox(width: DuskSpacing.space2),
                    DuskPillButton(
                      key: const Key('chat_list_new_button'),
                      label: '新对话',
                      icon: Icons.add_comment_outlined,
                      variant: DuskPillButtonVariant.subtle,
                      onPressed: () => context.go(AppRoutes.gallery),
                    ),
                  ],
                ),
                const SizedBox(height: DuskSpacing.space3),
                DuskPillButton(
                  key: const Key('chat_list_new_group_button'),
                  label: '发起群聊',
                  icon: Icons.group_add_outlined,
                  variant: DuskPillButtonVariant.subtle,
                  expanded: true,
                  onPressed: () => showGroupChatCreateSheet(context),
                ),
                const SizedBox(height: DuskSpacing.space4),
                if (value.isEmpty && groups.isEmpty)
                  _EmptyChatListCard(
                    onOpenGallery: () => context.go(AppRoutes.gallery),
                  )
                else ...<Widget>[
                  if (groups.isNotEmpty) ...<Widget>[
                    const _SectionLabel(label: '群聊'),
                    const SizedBox(height: DuskSpacing.space2),
                    for (final group in groups) ...<Widget>[
                      _GroupChatSummaryCard(
                        group: group,
                        characters: charById,
                        onTap:
                            () =>
                                context.go(AppRoutes.groupChatDetail(group.id)),
                        onDelete:
                            () => _confirmDeleteGroup(context, ref, group),
                      ),
                      const SizedBox(height: DuskSpacing.space3),
                    ],
                  ],
                  if (value.isNotEmpty) ...<Widget>[
                    if (groups.isNotEmpty) ...<Widget>[
                      const _SectionLabel(label: '单聊'),
                      const SizedBox(height: DuskSpacing.space2),
                    ],
                    for (final chat in value) ...<Widget>[
                      _ChatSummaryCard(
                        chat: chat,
                        character: charById[chat.characterId],
                        onTap: () => context.go(AppRoutes.chatDetail(chat.id)),
                        onDelete: () => _confirmDelete(context, ref, chat),
                      ),
                      const SizedBox(height: DuskSpacing.space3),
                    ],
                  ],
                ],
              ],
            ),
          },
        ),
      ),
    );
  }
}

class _EmptyChatListCard extends StatelessWidget {
  const _EmptyChatListCard({required this.onOpenGallery});

  final VoidCallback onOpenGallery;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final iconBg = Color.alphaBlend(
      colors.brandTintSubtle,
      colors.surfaceElevated2,
    );

    return SquircleCard(
      key: const Key('chat_list_empty_card'),
      borderRadius: DuskRadius.xl,
      padding: const EdgeInsets.all(DuskSpacing.space6),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: <Widget>[
          Container(
            width: 56,
            height: 56,
            decoration: ShapeDecoration(
              color: iconBg,
              shape: DuskRadius.squircle(DuskRadius.md),
            ),
            child: Icon(
              Icons.forum_outlined,
              size: 28,
              color: colors.brandPrimary,
            ),
          ),
          const SizedBox(height: DuskSpacing.space4),
          Text('还没有进行中的对话', style: DuskTypography.title(colors.textPrimary)),
          const SizedBox(height: DuskSpacing.space2),
          Text(
            '去角色库选一位角色，开始第一段对话吧。',
            textAlign: TextAlign.center,
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          const SizedBox(height: DuskSpacing.space5),
          DuskPillButton(
            key: const Key('chat_list_goto_gallery_button'),
            label: '前往角色库选择角色',
            icon: Icons.style_outlined,
            onPressed: onOpenGallery,
          ),
        ],
      ),
    );
  }
}

class _ChatSummaryCard extends StatelessWidget {
  const _ChatSummaryCard({
    required this.chat,
    required this.character,
    required this.onTap,
    required this.onDelete,
  });

  final ChatSummaryDto chat;
  final CharacterSummaryDto? character;
  final VoidCallback onTap;
  final VoidCallback onDelete;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final displayTitle =
        chat.title.trim().isNotEmpty
            ? chat.title.trim()
            : (character?.name ?? '未命名对话');
    final preview =
        chat.lastMessagePreview.trim().isNotEmpty
            ? chat.lastMessagePreview.trim()
            : '暂无消息内容';

    return SquircleCard(
      key: Key('chat_list_item_${chat.id}'),
      borderRadius: DuskRadius.md,
      padding: const EdgeInsets.all(DuskSpacing.space3),
      onTap: onTap,
      child: Row(
        children: <Widget>[
          ClipPath(
            clipper: DuskRadius.clipper(DuskRadius.squircle(DuskRadius.sm)),
            child: SizedBox(
              width: 52,
              height: 52,
              child: CharacterAvatarView(
                name: character?.name ?? displayTitle,
                avatarBlob: character?.avatarBlob,
              ),
            ),
          ),
          const SizedBox(width: DuskSpacing.space3),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Row(
                  children: <Widget>[
                    Expanded(
                      child: Text(
                        displayTitle,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: DuskTypography.subtitle(colors.textPrimary),
                      ),
                    ),
                    const SizedBox(width: DuskSpacing.space2),
                    DecoratedBox(
                      decoration: ShapeDecoration(
                        color: colors.surfaceElevated2,
                        shape: DuskRadius.pillShape(),
                      ),
                      child: Padding(
                        padding: const EdgeInsets.symmetric(
                          horizontal: DuskSpacing.space2,
                          vertical: 2,
                        ),
                        child: Text(
                          '${chat.messageCount} 条',
                          style: DuskTypography.mono(colors.textSecondary),
                        ),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: DuskSpacing.space1),
                Text(
                  preview,
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: DuskTypography.bodyCompact(colors.textSecondary),
                ),
              ],
            ),
          ),
          IconButton(
            key: Key('chat_delete_button_${chat.id}'),
            tooltip: '删除会话',
            constraints: const BoxConstraints(
              minWidth: DuskSpacing.minTouchTarget,
              minHeight: DuskSpacing.minTouchTarget,
            ),
            onPressed: onDelete,
            icon: Icon(Icons.delete_outline_rounded, color: colors.textMuted),
          ),
        ],
      ),
    );
  }
}

class _ChatListErrorView extends StatelessWidget {
  const _ChatListErrorView({
    required this.error,
    required this.bottomPadding,
    required this.onRetry,
  });

  final Object error;
  final double bottomPadding;
  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final err = error;
    final detail =
        err is DuskError
            ? formatChatError(err)
            : formatUserFriendlyError(err, fallback: '加载对话列表失败，请稍后重试。');

    return ListView(
      padding: EdgeInsets.fromLTRB(
        DuskSpacing.pagePaddingHorizontal,
        DuskSpacing.space6,
        DuskSpacing.pagePaddingHorizontal,
        bottomPadding,
      ),
      children: <Widget>[
        SquircleCard(
          borderRadius: DuskRadius.lg,
          padding: const EdgeInsets.all(DuskSpacing.space5),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: <Widget>[
              Icon(
                Icons.error_outline_rounded,
                size: 32,
                color: colors.semanticDanger,
              ),
              const SizedBox(height: DuskSpacing.space3),
              Text('加载对话列表失败', style: DuskTypography.title(colors.textPrimary)),
              const SizedBox(height: DuskSpacing.space2),
              Text(
                detail,
                textAlign: TextAlign.center,
                style: DuskTypography.bodyCompact(colors.textSecondary),
              ),
              const SizedBox(height: DuskSpacing.space4),
              DuskPillButton(
                label: '重试',
                icon: Icons.refresh_rounded,
                onPressed: onRetry,
              ),
            ],
          ),
        ),
      ],
    );
  }
}

/// Small section label separating group chats from single-character chats.
class _SectionLabel extends StatelessWidget {
  const _SectionLabel({required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return Text(label, style: DuskTypography.caption(colors.textSecondary));
  }
}

/// Group chat list tile with a combined multi-avatar badge.
class _GroupChatSummaryCard extends StatelessWidget {
  const _GroupChatSummaryCard({
    required this.group,
    required this.characters,
    required this.onTap,
    required this.onDelete,
  });

  final GroupChatSummaryDto group;
  final Map<String, CharacterSummaryDto> characters;
  final VoidCallback onTap;
  final VoidCallback onDelete;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final displayTitle =
        group.title.trim().isNotEmpty ? group.title.trim() : '未命名群聊';
    final preview =
        group.lastMessagePreview.trim().isNotEmpty
            ? group.lastMessagePreview.trim()
            : '暂无消息内容';
    final ids = group.memberCharacterIds.take(3).toList(growable: false);

    return SquircleCard(
      key: Key('group_chat_list_item_${group.id}'),
      borderRadius: DuskRadius.md,
      padding: const EdgeInsets.all(DuskSpacing.space3),
      onTap: onTap,
      child: Row(
        children: <Widget>[
          SizedBox(
            width: 52,
            height: 52,
            child:
                ids.isEmpty
                    ? Icon(Icons.groups_rounded, color: colors.textSecondary)
                    : Stack(
                      children: <Widget>[
                        for (var i = 0; i < ids.length; i++)
                          Positioned(
                            left: (i % 2) * 18.0,
                            top: (i ~/ 2) * 18.0,
                            child: ClipPath(
                              clipper: DuskRadius.clipper(
                                DuskRadius.squircle(DuskRadius.sm),
                              ),
                              child: SizedBox(
                                width: 34,
                                height: 34,
                                child: CharacterAvatarView(
                                  name: characters[ids[i]]?.name ?? ids[i],
                                  avatarBlob: characters[ids[i]]?.avatarBlob,
                                ),
                              ),
                            ),
                          ),
                      ],
                    ),
          ),
          const SizedBox(width: DuskSpacing.space3),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Row(
                  children: <Widget>[
                    Expanded(
                      child: Text(
                        displayTitle,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: DuskTypography.subtitle(colors.textPrimary),
                      ),
                    ),
                    const SizedBox(width: DuskSpacing.space2),
                    DecoratedBox(
                      decoration: ShapeDecoration(
                        color: colors.surfaceElevated2,
                        shape: DuskRadius.pillShape(),
                      ),
                      child: Padding(
                        padding: const EdgeInsets.symmetric(
                          horizontal: DuskSpacing.space2,
                          vertical: 2,
                        ),
                        child: Text(
                          '群聊 · ${group.memberCharacterIds.length} 人',
                          style: DuskTypography.mono(colors.textSecondary),
                        ),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: DuskSpacing.space1),
                Text(
                  preview,
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: DuskTypography.bodyCompact(colors.textSecondary),
                ),
              ],
            ),
          ),
          IconButton(
            key: Key('group_chat_delete_button_${group.id}'),
            tooltip: '删除群聊',
            constraints: const BoxConstraints(
              minWidth: DuskSpacing.minTouchTarget,
              minHeight: DuskSpacing.minTouchTarget,
            ),
            onPressed: onDelete,
            icon: Icon(Icons.delete_outline_rounded, color: colors.textMuted),
          ),
        ],
      ),
    );
  }
}
