import 'dart:convert';

import 'package:dusk_tavern/core/providers/conflict_provider.dart';
import 'package:dusk_tavern/core/providers/sync_provider.dart'
    show formatSyncTimestampLabel;
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_count_badge.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_floating_top_bar.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Single top-level field compared between the current and archived versions.
@immutable
class ConflictFieldDiff {
  const ConflictFieldDiff({
    required this.field,
    required this.currentValue,
    required this.incomingValue,
  });

  final String field;
  final String currentValue;
  final String incomingValue;

  bool get isChanged => currentValue != incomingValue;
}

/// Compares the current effective payload with the archived conflict copy and
/// returns one entry per top-level field.
///
/// Falls back to a single raw-content entry when either side is not a JSON
/// object, so corrupted archives still show a usable comparison.
List<ConflictFieldDiff> computeConflictFieldDiffs({
  required String currentJson,
  required String incomingJson,
}) {
  final current = _tryDecodeObject(currentJson);
  final incoming = _tryDecodeObject(incomingJson);
  if (current == null || incoming == null) {
    final rawCurrent = currentJson.trim();
    final rawIncoming = incomingJson.trim();
    if (rawCurrent == rawIncoming) {
      return const <ConflictFieldDiff>[];
    }
    return <ConflictFieldDiff>[
      ConflictFieldDiff(
        field: '整体内容',
        currentValue: rawCurrent,
        incomingValue: rawIncoming,
      ),
    ];
  }

  final fields = <String>{...current.keys, ...incoming.keys}.toList()..sort();
  return <ConflictFieldDiff>[
    for (final field in fields)
      ConflictFieldDiff(
        field: field,
        currentValue: _formatFieldValue(current[field]),
        incomingValue: _formatFieldValue(incoming[field]),
      ),
  ];
}

Map<String, dynamic>? _tryDecodeObject(String raw) {
  if (raw.trim().isEmpty) {
    return null;
  }
  try {
    final decoded = jsonDecode(raw);
    if (decoded is Map<String, dynamic>) {
      return decoded;
    }
    if (decoded is Map) {
      return <String, dynamic>{
        for (final entry in decoded.entries) entry.key.toString(): entry.value,
      };
    }
    return null;
  } catch (_) {
    return null;
  }
}

String _formatFieldValue(Object? value) {
  if (value == null) {
    return '（无）';
  }
  if (value is String) {
    return value.isEmpty ? '（空）' : value;
  }
  try {
    return jsonEncode(value);
  } catch (_) {
    return value.toString();
  }
}

const Map<String, String> _kFriendlyFieldLabels = <String, String>{
  'name': '名称',
  'title': '标题',
  'description': '简介',
  'personality': '性格设定',
  'scenario': '背景场景',
  'first_mes': '开场白',
  'mes_example': '对话示例',
  'system_prompt': '系统提示词',
  'post_history_instructions': '后置指令',
  'creator_notes': '作者备注',
  'tags': '标签',
  'entries': '词条列表',
  'data': '主体内容',
  'prompts': '提示词编排',
  'regex_scripts': '正则规则',
  'members': '群聊成员',
  'author_note': '作者注释',
  'updated_at': '更新时间',
  'created_at': '创建时间',
};

const Set<String> _kInternalMetaFields = <String>{
  'schema_version',
  'updated_hlc',
  'content_hash',
  'id',
  'extensions',
};

String _friendlyConflictFieldLabel(String rawField) {
  return _kFriendlyFieldLabels[rawField] ?? rawField;
}

String _truncateForDisplay(String value, {bool expanded = false}) {
  if (expanded) {
    return value;
  }
  const maxRunes = 160;
  final runes = value.runes.toList(growable: false);
  if (runes.length <= maxRunes) {
    return value;
  }
  return '${String.fromCharCodes(runes.take(maxRunes))}…';
}

/// Plain user-facing label for an archived conflict entity type.
String conflictEntityTypeLabel(String entityType) {
  return switch (entityType) {
    'character' => '角色卡',
    'persona' => '用户人设',
    'world_info' => '世界书',
    'preset' => '预设',
    'chat' || 'chatmeta' => '对话信息',
    'group_chat' || 'groupmeta' => '群聊信息',
    _ => '数据项目',
  };
}

String _resolutionSuccessMessage(ConflictResolutionDto resolution) {
  return switch (resolution) {
    ConflictResolutionDto.keepCurrent => '已保留本机当前版本，冲突副本已清理。',
    ConflictResolutionDto.acceptIncoming => '已采用同步归档副本，本机内容已更新。',
    ConflictResolutionDto.duplicateAsNew => '已另存为新项目，两份内容都已保留。',
  };
}

/// Visual Conflict Center (`/settings/sync/conflicts`) comparing the current
/// effective entity against its archived conflict copy and applying a
/// three-way resolution.
class ConflictCenterScreen extends ConsumerStatefulWidget {
  const ConflictCenterScreen({super.key});

  @override
  ConsumerState<ConflictCenterScreen> createState() =>
      _ConflictCenterScreenState();
}

class _ConflictCenterScreenState extends ConsumerState<ConflictCenterScreen> {
  String? _expandedFileName;
  String? _resolvingFileName;
  ConflictResolutionDto? _resolvingChoice;
  final Set<String> _expandedFullFields = <String>{};
  bool _showUnchangedFields = false;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final conflictsAsync = ref.watch(conflictListProvider);
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

    return DuskSubPageScaffold(
      title: '冲突中心',
      backButtonKey: const Key('conflict_center_back'),
      backTooltip: '返回多端同步',
      onBack:
          () =>
              context.canPop()
                  ? context.pop()
                  : context.go(AppRoutes.settingsSync),
      actions: <Widget>[
        IconButton(
          key: const Key('conflict_center_refresh'),
          tooltip: '刷新冲突列表',
          onPressed:
              conflictsAsync.isLoading
                  ? null
                  : () => ref.read(conflictListProvider.notifier).refresh(),
          icon: const Icon(Icons.refresh_rounded),
        ),
      ],
      body: ListView(
        key: const Key('conflict_center_list'),
        padding: EdgeInsets.fromLTRB(
          DuskSpacing.pagePaddingHorizontal,
          DuskSpacing.space3,
          DuskSpacing.pagePaddingHorizontal,
          bottomPadding,
        ),
        children: <Widget>[
          Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(
                maxWidth: DuskSpacing.maxReadingWidth,
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: <Widget>[
                  _buildSummaryCard(colors, conflictsAsync),
                  const SizedBox(height: DuskSpacing.space4),
                  ..._buildOriginChatsSection(colors),
                  const SizedBox(height: DuskSpacing.space4),
                  ..._buildConflictSection(colors, conflictsAsync),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildSummaryCard(
    DuskThemeColors colors,
    AsyncValue<List<ConflictSummaryDto>> conflictsAsync,
  ) {
    final count = switch (conflictsAsync) {
      AsyncData(:final value) => value.length,
      _ => 0,
    };

    return SquircleCard(
      key: const Key('conflict_summary_card'),
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space4),
      child: Row(
        children: <Widget>[
          Icon(
            count > 0
                ? Icons.warning_amber_rounded
                : Icons.check_circle_outline_rounded,
            color: count > 0 ? colors.semanticWarning : colors.semanticSuccess,
            size: 24,
          ),
          const SizedBox(width: DuskSpacing.space3),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(
                  '未决冲突 $count 项',
                  key: const Key('conflict_summary_count'),
                  style: DuskTypography.subtitle(colors.textPrimary),
                ),
                const SizedBox(height: 2),
                Text(
                  count > 0
                      ? '对比后由你决定保留哪一份，两份内容都不会被自动覆盖。'
                      : '同步发现两份不同修改时，会安全保留在这里等你决定。',
                  style: DuskTypography.caption(colors.textSecondary),
                ),
              ],
            ),
          ),
          if (count > 0) ...<Widget>[
            const SizedBox(width: DuskSpacing.space2),
            DuskCountBadge(
              key: const Key('conflict_summary_badge'),
              count: count,
            ),
          ],
        ],
      ),
    );
  }

  List<Widget> _buildOriginChatsSection(DuskThemeColors colors) {
    final originAsync = ref.watch(conflictOriginChatsProvider);
    return originAsync.when<List<Widget>>(
      data: (chats) {
        if (chats.isEmpty) {
          return const <Widget>[];
        }
        return <Widget>[
          _sectionLabel(colors, '合并保留的候选回复'),
          for (final chat in chats) ...<Widget>[
            SquircleCard(
              key: Key('conflict_origin_chat_${chat.chatId}'),
              borderRadius: DuskRadius.md,
              padding: const EdgeInsets.all(DuskSpacing.space3),
              onTap: () => context.go(AppRoutes.chatDetail(chat.chatId)),
              child: Row(
                children: <Widget>[
                  Icon(
                    Icons.forum_outlined,
                    color: colors.brandPrimary,
                    size: 20,
                  ),
                  const SizedBox(width: DuskSpacing.space3),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Text(
                          chat.title,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: DuskTypography.subtitle(colors.textPrimary),
                        ),
                        const SizedBox(height: 2),
                        Text(
                          '保留了 ${chat.mergedReplyCount} 条合并候选回复，可前往对话查看。',
                          style: DuskTypography.caption(colors.textSecondary),
                        ),
                      ],
                    ),
                  ),
                  Icon(Icons.chevron_right_rounded, color: colors.textMuted),
                ],
              ),
            ),
            const SizedBox(height: DuskSpacing.space2),
          ],
          const SizedBox(height: DuskSpacing.space2),
        ];
      },
      loading: () => const <Widget>[],
      error: (_, _) => const <Widget>[],
    );
  }

  List<Widget> _buildConflictSection(
    DuskThemeColors colors,
    AsyncValue<List<ConflictSummaryDto>> conflictsAsync,
  ) {
    return conflictsAsync.when<List<Widget>>(
      data: (conflicts) {
        if (conflicts.isEmpty) {
          return <Widget>[_buildEmptyState(colors)];
        }
        return <Widget>[
          _sectionLabel(colors, '待处理冲突'),
          for (final conflict in conflicts) ...<Widget>[
            _buildConflictCard(colors, conflict),
            const SizedBox(height: DuskSpacing.space3),
          ],
        ];
      },
      loading:
          () => const <Widget>[
            Padding(
              padding: EdgeInsets.symmetric(vertical: DuskSpacing.space6),
              child: Center(child: CircularProgressIndicator()),
            ),
          ],
      error: (err, _) => <Widget>[_buildErrorState(colors, err)],
    );
  }

  Widget _buildEmptyState(DuskThemeColors colors) {
    return SquircleCard(
      key: const Key('conflict_empty_state'),
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.symmetric(
        vertical: DuskSpacing.space8,
        horizontal: DuskSpacing.space4,
      ),
      child: Column(
        children: <Widget>[
          Icon(Icons.inbox_outlined, size: 40, color: colors.semanticSuccess),
          const SizedBox(height: DuskSpacing.space3),
          Text(
            '当前没有待处理冲突',
            key: const Key('conflict_empty_title'),
            style: DuskTypography.title(colors.textPrimary),
          ),
          const SizedBox(height: DuskSpacing.space2),
          Text(
            '同步发现两份不同修改时，会安全保留在这里等你决定。',
            textAlign: TextAlign.center,
            style: DuskTypography.caption(colors.textSecondary),
          ),
        ],
      ),
    );
  }

  Widget _buildErrorState(DuskThemeColors colors, Object err) {
    return SquircleCard(
      key: const Key('conflict_error_state'),
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space4),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          Text(
            formatUserFriendlyError(err, fallback: '加载冲突列表失败，请稍后重试。'),
            style: DuskTypography.bodyCompact(colors.semanticDanger),
          ),
          const SizedBox(height: DuskSpacing.space3),
          Align(
            alignment: Alignment.centerLeft,
            child: DuskPillButton(
              key: const Key('conflict_retry_button'),
              label: '重试',
              variant: DuskPillButtonVariant.subtle,
              onPressed:
                  () => ref.read(conflictListProvider.notifier).refresh(),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildConflictCard(
    DuskThemeColors colors,
    ConflictSummaryDto conflict,
  ) {
    final expanded = _expandedFileName == conflict.fileName;
    return SquircleCard(
      key: Key('conflict_item_${conflict.fileName}'),
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space4),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          InkWell(
            key: Key('conflict_header_${conflict.fileName}'),
            borderRadius: BorderRadius.circular(DuskRadius.sm),
            onTap: () => _toggleExpanded(conflict.fileName),
            child: Padding(
              padding: const EdgeInsets.symmetric(vertical: DuskSpacing.space1),
              child: Row(
                children: <Widget>[
                  Icon(
                    Icons.warning_amber_rounded,
                    color: colors.semanticWarning,
                    size: 20,
                  ),
                  const SizedBox(width: DuskSpacing.space3),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Text(
                          '${conflictEntityTypeLabel(conflict.entityType)}冲突',
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: DuskTypography.subtitle(colors.textPrimary),
                        ),
                        const SizedBox(height: 2),
                        Text(
                          '发现于 ${formatSyncTimestampLabel(conflict.detectedAt)}',
                          style: DuskTypography.caption(colors.textSecondary),
                        ),
                      ],
                    ),
                  ),
                  Icon(
                    expanded
                        ? Icons.expand_less_rounded
                        : Icons.expand_more_rounded,
                    color: colors.textMuted,
                  ),
                ],
              ),
            ),
          ),
          if (expanded) _buildExpandedPanel(colors, conflict),
        ],
      ),
    );
  }

  Widget _buildExpandedPanel(
    DuskThemeColors colors,
    ConflictSummaryDto conflict,
  ) {
    final detailAsync = ref.watch(conflictDetailProvider(conflict.fileName));
    return Padding(
      padding: const EdgeInsets.only(top: DuskSpacing.space3),
      child: detailAsync.when(
        data: (detail) => _buildComparePanel(colors, detail),
        loading:
            () => Padding(
              padding: const EdgeInsets.symmetric(vertical: DuskSpacing.space3),
              child: LinearProgressIndicator(
                borderRadius: BorderRadius.circular(999),
              ),
            ),
        error:
            (err, _) => Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: <Widget>[
                Text(
                  formatUserFriendlyError(err, fallback: '加载冲突详情失败，请稍后重试。'),
                  style: DuskTypography.caption(colors.semanticDanger),
                ),
                const SizedBox(height: DuskSpacing.space2),
                Align(
                  alignment: Alignment.centerLeft,
                  child: DuskPillButton(
                    key: Key('conflict_detail_retry_${conflict.fileName}'),
                    label: '重试',
                    variant: DuskPillButtonVariant.subtle,
                    onPressed:
                        () => ref.invalidate(
                          conflictDetailProvider(conflict.fileName),
                        ),
                  ),
                ),
              ],
            ),
      ),
    );
  }

  Widget _buildComparePanel(DuskThemeColors colors, ConflictDetailDto detail) {
    final allDiffs = computeConflictFieldDiffs(
      currentJson: detail.currentJson,
      incomingJson: detail.incomingJson,
    );
    final readableDiffs = allDiffs
        .where((d) => !_kInternalMetaFields.contains(d.field))
        .toList(growable: false);
    final baseDiffs = readableDiffs.isNotEmpty ? readableDiffs : allDiffs;
    final changedDiffs = baseDiffs
        .where((d) => d.isChanged)
        .toList(growable: false);
    final visibleDiffs =
        (_showUnchangedFields || changedDiffs.isEmpty)
            ? baseDiffs
            : changedDiffs;
    final changedCount = changedDiffs.length;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Divider(height: 1, color: colors.borderSubtle),
        const SizedBox(height: DuskSpacing.space3),
        Row(
          children: <Widget>[
            Expanded(
              child: Text(
                '共 $changedCount 处内容不同',
                key: const Key('conflict_diff_summary'),
                style: DuskTypography.caption(colors.textSecondary),
              ),
            ),
            if (baseDiffs.length > changedDiffs.length &&
                changedDiffs.isNotEmpty)
              TextButton(
                onPressed:
                    () => setState(
                      () => _showUnchangedFields = !_showUnchangedFields,
                    ),
                style: TextButton.styleFrom(
                  visualDensity: VisualDensity.compact,
                ),
                child: Text(_showUnchangedFields ? '仅看不同项' : '查看全部项'),
              ),
          ],
        ),
        const SizedBox(height: DuskSpacing.space2),
        LayoutBuilder(
          builder: (context, constraints) {
            final currentPane = _buildVersionPane(
              colors,
              detail: detail,
              diffs: visibleDiffs,
              isCurrent: true,
            );
            final incomingPane = _buildVersionPane(
              colors,
              detail: detail,
              diffs: visibleDiffs,
              isCurrent: false,
            );
            if (constraints.maxWidth >= 600) {
              return Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  Expanded(child: currentPane),
                  const SizedBox(width: DuskSpacing.space3),
                  Expanded(child: incomingPane),
                ],
              );
            }
            return Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: <Widget>[
                currentPane,
                const SizedBox(height: DuskSpacing.space3),
                incomingPane,
              ],
            );
          },
        ),
        const SizedBox(height: DuskSpacing.space4),
        _buildActionBar(colors, detail),
      ],
    );
  }

  Widget _buildVersionPane(
    DuskThemeColors colors, {
    required ConflictDetailDto detail,
    required List<ConflictFieldDiff> diffs,
    required bool isCurrent,
  }) {
    final accent = isCurrent ? colors.semanticInfo : colors.semanticWarning;
    final paneBg =
        isCurrent ? colors.surfaceElevated2 : colors.surfaceElevated2;
    final title = isCurrent ? '本机当前生效版本' : '同步归档副本';
    final name = isCurrent ? detail.currentName : detail.incomingName;
    final updatedAt =
        isCurrent ? detail.currentUpdatedAt : detail.incomingUpdatedAt;
    final deviceShort = isCurrent ? null : detail.incomingDeviceShort;

    return Container(
      key: Key(isCurrent ? 'conflict_pane_current' : 'conflict_pane_incoming'),
      padding: const EdgeInsets.all(DuskSpacing.space3),
      decoration: ShapeDecoration(
        color: paneBg,
        shape: DuskRadius.squircle(
          DuskRadius.md,
          side: BorderSide(color: accent.withValues(alpha: 0.4)),
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Row(
            children: <Widget>[
              Icon(
                isCurrent ? Icons.smartphone_rounded : Icons.cloud_outlined,
                size: 18,
                color: accent,
              ),
              const SizedBox(width: DuskSpacing.space2),
              Expanded(
                child: Text(title, style: DuskTypography.subtitle(accent)),
              ),
            ],
          ),
          const SizedBox(height: DuskSpacing.space2),
          _buildMetaRow(
            colors,
            '名称',
            name == null || name.isEmpty ? '（未填写）' : name,
          ),
          _buildMetaRow(
            colors,
            '修改时间',
            updatedAt == null || updatedAt.isEmpty
                ? '（未记录）'
                : formatSyncTimestampLabel(updatedAt),
          ),
          if (deviceShort != null && deviceShort.isNotEmpty)
            _buildMetaRow(colors, '来源设备', deviceShort),
          const SizedBox(height: DuskSpacing.space2),
          for (final diff in diffs)
            _buildFieldRow(colors, diff, isCurrent: isCurrent),
        ],
      ),
    );
  }

  Widget _buildMetaRow(DuskThemeColors colors, String label, String value) {
    return Padding(
      padding: const EdgeInsets.only(bottom: DuskSpacing.space1),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Text(label, style: DuskTypography.caption(colors.textMuted)),
          const SizedBox(width: DuskSpacing.space2),
          Expanded(
            child: Text(
              value,
              style: DuskTypography.caption(colors.textSecondary),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildFieldRow(
    DuskThemeColors colors,
    ConflictFieldDiff diff, {
    required bool isCurrent,
  }) {
    final value = isCurrent ? diff.currentValue : diff.incomingValue;
    final fieldKey = '${diff.field}_${isCurrent ? 'current' : 'incoming'}';
    final isExpanded = _expandedFullFields.contains(fieldKey);
    final isLong = value.runes.length > 160;
    return Container(
      key: Key('conflict_field_$fieldKey'),
      margin: const EdgeInsets.only(bottom: DuskSpacing.space1),
      padding: const EdgeInsets.symmetric(
        horizontal: DuskSpacing.space2,
        vertical: DuskSpacing.space1,
      ),
      decoration: ShapeDecoration(
        color: diff.isChanged ? colors.semanticWarningTint : Colors.transparent,
        shape: DuskRadius.squircle(DuskRadius.sm),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Text(
            _friendlyConflictFieldLabel(diff.field),
            style: DuskTypography.caption(colors.textMuted),
          ),
          Text(
            _truncateForDisplay(value, expanded: isExpanded),
            style: DuskTypography.bodyCompact(
              diff.isChanged ? colors.textPrimary : colors.textSecondary,
            ),
          ),
          if (isLong)
            Align(
              alignment: Alignment.centerRight,
              child: TextButton(
                onPressed: () {
                  setState(() {
                    if (isExpanded) {
                      _expandedFullFields.remove(fieldKey);
                    } else {
                      _expandedFullFields.add(fieldKey);
                    }
                  });
                },
                style: TextButton.styleFrom(
                  visualDensity: VisualDensity.compact,
                  padding: EdgeInsets.zero,
                ),
                child: Text(isExpanded ? '收起' : '展开全文'),
              ),
            ),
        ],
      ),
    );
  }

  Widget _buildActionBar(DuskThemeColors colors, ConflictDetailDto detail) {
    final busy = _resolvingFileName == detail.fileName;
    final fileName = detail.fileName;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Text('选择处理方式', style: DuskTypography.caption(colors.textSecondary)),
        const SizedBox(height: DuskSpacing.space2),
        Wrap(
          spacing: DuskSpacing.space2,
          runSpacing: DuskSpacing.space2,
          children: <Widget>[
            DuskPillButton(
              key: Key('conflict_action_keep_current_$fileName'),
              label: '保留当前',
              icon: Icons.check_rounded,
              isLoading:
                  busy && _resolvingChoice == ConflictResolutionDto.keepCurrent,
              onPressed:
                  busy
                      ? null
                      : () =>
                          _resolve(fileName, ConflictResolutionDto.keepCurrent),
            ),
            DuskPillButton(
              key: Key('conflict_action_accept_incoming_$fileName'),
              label: '采用此副本',
              icon: Icons.download_rounded,
              variant: DuskPillButtonVariant.secondary,
              isLoading:
                  busy &&
                  _resolvingChoice == ConflictResolutionDto.acceptIncoming,
              onPressed:
                  busy
                      ? null
                      : () => _resolve(
                        fileName,
                        ConflictResolutionDto.acceptIncoming,
                      ),
            ),
            DuskPillButton(
              key: Key('conflict_action_duplicate_as_new_$fileName'),
              label: '另存为新项目',
              icon: Icons.copy_all_rounded,
              variant: DuskPillButtonVariant.subtle,
              isLoading:
                  busy &&
                  _resolvingChoice == ConflictResolutionDto.duplicateAsNew,
              onPressed:
                  busy
                      ? null
                      : () => _resolve(
                        fileName,
                        ConflictResolutionDto.duplicateAsNew,
                      ),
            ),
          ],
        ),
      ],
    );
  }

  Widget _sectionLabel(DuskThemeColors colors, String text) {
    return Padding(
      padding: const EdgeInsets.only(
        left: DuskSpacing.space2,
        bottom: DuskSpacing.space2,
      ),
      child: Text(
        text,
        style: DuskTypography.caption(
          colors.textSecondary,
        ).copyWith(fontWeight: FontWeight.w600),
      ),
    );
  }

  void _toggleExpanded(String fileName) {
    setState(() {
      _expandedFileName = _expandedFileName == fileName ? null : fileName;
    });
  }

  Future<void> _resolve(
    String fileName,
    ConflictResolutionDto resolution,
  ) async {
    if (_resolvingFileName != null) {
      return;
    }
    if (resolution != ConflictResolutionDto.duplicateAsNew) {
      final colors = DuskThemeColors.of(context);
      final isKeepCurrent = resolution == ConflictResolutionDto.keepCurrent;
      final confirmed = await showDialog<bool>(
        context: context,
        builder:
            (ctx) => AlertDialog(
              backgroundColor: colors.surfaceElevated2,
              shape: DuskRadius.squircle(DuskRadius.lg),
              title: Text(
                isKeepCurrent ? '确认保留本机版本？' : '确认采用同步副本？',
                style: DuskTypography.title(colors.textPrimary),
              ),
              content: Text(
                isKeepCurrent
                    ? '将保留本机当前内容并清理同步归档副本，此操作无法撤销。'
                    : '将使用同步归档副本覆盖本机当前内容，此操作无法撤销。若需同时保留两份，请选择「另存为新项目」。',
                style: DuskTypography.bodyCompact(colors.textSecondary),
              ),
              actions: <Widget>[
                TextButton(
                  onPressed: () => Navigator.of(ctx).pop(false),
                  child: const Text('取消'),
                ),
                TextButton(
                  onPressed: () => Navigator.of(ctx).pop(true),
                  style: TextButton.styleFrom(
                    foregroundColor:
                        isKeepCurrent
                            ? colors.brandPrimary
                            : colors.semanticWarning,
                  ),
                  child: Text(isKeepCurrent ? '确认保留' : '确认采用'),
                ),
              ],
            ),
      );
      if (confirmed != true || !mounted) {
        return;
      }
    }
    final messenger = ScaffoldMessenger.of(context);
    setState(() {
      _resolvingFileName = fileName;
      _resolvingChoice = resolution;
    });
    try {
      await ref
          .read(conflictListProvider.notifier)
          .resolve(fileName: fileName, resolution: resolution);
      if (!mounted) {
        return;
      }
      setState(() {
        _expandedFileName = null;
      });
      messenger.showSnackBar(
        SnackBar(content: Text(_resolutionSuccessMessage(resolution))),
      );
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'sync',
        action: 'resolve_conflict',
        error: err,
        contextSummary: '处理冲突失败',
      );
      if (!mounted) {
        return;
      }
      messenger.showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(err, fallback: '处理冲突未能完成，请稍后重试。'),
          ),
        ),
      );
    } finally {
      if (mounted) {
        setState(() {
          _resolvingFileName = null;
          _resolvingChoice = null;
        });
      }
    }
  }
}
