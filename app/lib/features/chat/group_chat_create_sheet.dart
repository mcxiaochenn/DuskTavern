import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/group_chat_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_option_pill.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Opens the "start a group chat" bottom sheet.
Future<void> showGroupChatCreateSheet(BuildContext context) {
  return showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    backgroundColor: Colors.transparent,
    builder: (sheetContext) => const GroupChatCreateSheet(),
  );
}

/// Bottom sheet for starting a group chat with at least two characters.
class GroupChatCreateSheet extends ConsumerStatefulWidget {
  const GroupChatCreateSheet({super.key});

  @override
  ConsumerState<GroupChatCreateSheet> createState() =>
      _GroupChatCreateSheetState();
}

class _GroupChatCreateSheetState extends ConsumerState<GroupChatCreateSheet> {
  final TextEditingController _titleController = TextEditingController();
  final Set<String> _selectedIds = <String>{};
  GroupActivationStrategyDto _strategy = GroupActivationStrategyDto.natural;
  bool _isSubmitting = false;

  @override
  void dispose() {
    _titleController.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    if (_selectedIds.length < 2 || _isSubmitting) {
      return;
    }
    final router = GoRouter.of(context);
    final messenger = ScaffoldMessenger.of(context);
    setState(() => _isSubmitting = true);
    try {
      final meta = await ref
          .read(groupChatListProvider.notifier)
          .createGroupChat(
            title: _titleController.text.trim(),
            memberCharacterIds: _selectedIds.toList(growable: false),
            activationStrategy: _strategy,
          );
      if (!mounted) {
        return;
      }
      Navigator.of(context).pop();
      router.go(AppRoutes.groupChatDetail(meta.id));
    } catch (error) {
      if (!mounted) {
        return;
      }
      setState(() => _isSubmitting = false);
      logSilentWidgetError(
        ref,
        category: 'group_chat',
        action: 'create_group_chat',
        error: error,
        contextSummary: '创建群聊失败',
      );
      messenger.showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(error, fallback: '创建群聊失败，请稍后重试。'),
          ),
        ),
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final characters = switch (ref.watch(galleryProvider)) {
      AsyncData(:final value) => value,
      _ => const <CharacterSummaryDto>[],
    };
    final canSubmit = _selectedIds.length >= 2 && !_isSubmitting;

    final maxSheetHeight = MediaQuery.sizeOf(context).height * 0.88;
    final bottomInset = MediaQuery.viewInsetsOf(context).bottom;

    return Padding(
      padding: EdgeInsets.only(bottom: bottomInset),
      child: ConstrainedBox(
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
                        margin: const EdgeInsets.only(
                          bottom: DuskSpacing.space3,
                        ),
                        decoration: ShapeDecoration(
                          color: colors.borderStrong,
                          shape: DuskRadius.pillShape(),
                        ),
                      ),
                    ),
                    Text(
                      '发起群聊',
                      style: DuskTypography.title(colors.textPrimary),
                    ),
                    const SizedBox(height: DuskSpacing.space1),
                    Text(
                      '至少选择 2 位角色，群聊标题可留空（自动使用角色名）。',
                      style: DuskTypography.caption(colors.textSecondary),
                    ),
                    const SizedBox(height: DuskSpacing.space3),
                    TextField(
                      key: const Key('group_create_title_input'),
                      controller: _titleController,
                      textInputAction: TextInputAction.done,
                      style: DuskTypography.body(colors.textPrimary),
                      decoration: InputDecoration(
                        isDense: true,
                        hintText: '群聊标题（可选）',
                        hintStyle: DuskTypography.bodyCompact(colors.textMuted),
                        filled: true,
                        fillColor: colors.surfaceBase,
                        border: OutlineInputBorder(
                          borderRadius: BorderRadius.circular(DuskRadius.sm),
                          borderSide: BorderSide(color: colors.borderSubtle),
                        ),
                      ),
                    ),
                    const SizedBox(height: DuskSpacing.space3),
                    ConstrainedBox(
                      constraints: const BoxConstraints(maxHeight: 260),
                      child:
                          characters.isEmpty
                              ? Center(
                                child: Padding(
                                  padding: const EdgeInsets.symmetric(
                                    vertical: DuskSpacing.space4,
                                  ),
                                  child: Text(
                                    '角色库暂无可用角色',
                                    style: DuskTypography.bodyCompact(
                                      colors.textSecondary,
                                    ),
                                  ),
                                ),
                              )
                              : ListView.builder(
                                key: const Key('group_create_character_list'),
                                shrinkWrap: true,
                                itemCount: characters.length,
                                itemBuilder: (context, index) {
                                  final character = characters[index];
                                  final selected = _selectedIds.contains(
                                    character.id,
                                  );
                                  return CheckboxListTile(
                                    key: Key(
                                      'group_create_member_${character.id}',
                                    ),
                                    value: selected,
                                    contentPadding: EdgeInsets.zero,
                                    controlAffinity:
                                        ListTileControlAffinity.leading,
                                    title: Text(
                                      character.name,
                                      style: DuskTypography.subtitle(
                                        colors.textPrimary,
                                      ),
                                    ),
                                    onChanged: (next) {
                                      setState(() {
                                        if (next ?? false) {
                                          _selectedIds.add(character.id);
                                        } else {
                                          _selectedIds.remove(character.id);
                                        }
                                      });
                                    },
                                  );
                                },
                              ),
                    ),
                    const SizedBox(height: DuskSpacing.space3),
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
                          key: const Key('group_create_strategy_natural'),
                          label: '自然触发',
                          selected:
                              _strategy == GroupActivationStrategyDto.natural,
                          onTap:
                              () => setState(
                                () =>
                                    _strategy =
                                        GroupActivationStrategyDto.natural,
                              ),
                        ),
                        DuskOptionPill(
                          key: const Key('group_create_strategy_list'),
                          label: '列表轮询',
                          selected:
                              _strategy == GroupActivationStrategyDto.list,
                          onTap:
                              () => setState(
                                () =>
                                    _strategy = GroupActivationStrategyDto.list,
                              ),
                        ),
                        DuskOptionPill(
                          key: const Key('group_create_strategy_manual'),
                          label: '手动点名',
                          selected:
                              _strategy == GroupActivationStrategyDto.manual,
                          onTap:
                              () => setState(
                                () =>
                                    _strategy =
                                        GroupActivationStrategyDto.manual,
                              ),
                        ),
                      ],
                    ),
                    const SizedBox(height: DuskSpacing.space3),
                    if (_selectedIds.length < 2)
                      Padding(
                        padding: const EdgeInsets.only(
                          bottom: DuskSpacing.space2,
                        ),
                        child: Text(
                          '还需选择 ${2 - _selectedIds.length} 位角色',
                          key: const Key('group_create_hint'),
                          style: DuskTypography.caption(colors.semanticWarning),
                        ),
                      ),
                    DuskPillButton(
                      key: const Key('group_create_submit_button'),
                      label: '创建群聊',
                      icon: Icons.group_add_outlined,
                      expanded: true,
                      isLoading: _isSubmitting,
                      onPressed: canSubmit ? _submit : null,
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}
