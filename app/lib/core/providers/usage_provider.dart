import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/api/usage.dart' as rust_usage;
import 'package:flutter_riverpod/flutter_riverpod.dart';

enum UsageRangePreset { today, days7, days30, thisMonth }

/// Overridable usage & model catalog repository for tests.
abstract class UsageRepository {
  Future<List<ModelCatalogEntryDto>> listModelCatalog();
  Future<ModelCatalogEntryDto?> matchModelProfile(
    String modelId,
    String baseUrl,
  );
  Future<ModelCatalogEntryDto> upsertPricingRule(ModelCatalogEntryDto dto);
  Future<bool> deletePricingRule(String id);
  Future<void> setBuiltinRuleEnabled(String id, bool enabled);
  Future<void> validateRegex(String pattern);
  Future<UsageSummaryReportDto> querySummary({
    String? startTs,
    String? endTs,
    required UsageGroupByDto groupBy,
  });
  Future<ChatUsageReportDto> getChatUsage(String chatId, {int limit = 30});
  Future<int> clearUsage({String? beforeTs});
  Future<String> exportCsv({String? startTs, String? endTs});
  Future<UsageBudgetConfigDto> getBudget();
  Future<UsageBudgetStatusDto> setBudget(UsageBudgetConfigDto config);
}

class RustUsageRepository implements UsageRepository {
  @override
  Future<List<ModelCatalogEntryDto>> listModelCatalog() =>
      rust_usage.listModelCatalog();

  @override
  Future<ModelCatalogEntryDto?> matchModelProfile(
    String modelId,
    String baseUrl,
  ) => rust_usage.matchModelProfileApi(modelId: modelId, baseUrl: baseUrl);

  @override
  Future<ModelCatalogEntryDto> upsertPricingRule(ModelCatalogEntryDto dto) =>
      rust_usage.upsertModelPricingRule(dto: dto);

  @override
  Future<bool> deletePricingRule(String id) =>
      rust_usage.deleteModelPricingRule(id: id);

  @override
  Future<void> setBuiltinRuleEnabled(String id, bool enabled) =>
      rust_usage.setBuiltinModelRuleEnabled(id: id, enabled: enabled);

  @override
  Future<void> validateRegex(String pattern) =>
      rust_usage.validateModelRegexApi(pattern: pattern);

  @override
  Future<UsageSummaryReportDto> querySummary({
    String? startTs,
    String? endTs,
    required UsageGroupByDto groupBy,
  }) => rust_usage.queryUsageSummary(
    startTs: startTs,
    endTs: endTs,
    groupBy: groupBy,
  );

  @override
  Future<ChatUsageReportDto> getChatUsage(String chatId, {int limit = 30}) =>
      rust_usage.getChatUsage(chatId: chatId, recentLimit: limit);

  @override
  Future<int> clearUsage({String? beforeTs}) async {
    final removed = await rust_usage.clearUsageRecords(beforeTs: beforeTs);
    return removed.toInt();
  }

  @override
  Future<String> exportCsv({String? startTs, String? endTs}) =>
      rust_usage.exportUsageCsv(startTs: startTs, endTs: endTs);

  @override
  Future<UsageBudgetConfigDto> getBudget() => rust_usage.getUsageBudget();

  @override
  Future<UsageBudgetStatusDto> setBudget(UsageBudgetConfigDto config) =>
      rust_usage.setUsageBudget(dto: config);
}

final usageRepositoryProvider = Provider<UsageRepository>(
  (ref) => RustUsageRepository(),
);

final modelCatalogProvider = FutureProvider<List<ModelCatalogEntryDto>>((
  ref,
) async {
  await ref.watch(coreStatusProvider.future);
  return ref.watch(usageRepositoryProvider).listModelCatalog();
});

class UsageRangeNotifier extends Notifier<UsageRangePreset> {
  @override
  UsageRangePreset build() => UsageRangePreset.days30;
  void select(UsageRangePreset preset) => state = preset;
}

final usageRangeProvider =
    NotifierProvider<UsageRangeNotifier, UsageRangePreset>(
      UsageRangeNotifier.new,
    );

class UsageGroupNotifier extends Notifier<UsageGroupByDto> {
  @override
  UsageGroupByDto build() => UsageGroupByDto.day;
  void select(UsageGroupByDto group) => state = group;
}

final usageGroupProvider =
    NotifierProvider<UsageGroupNotifier, UsageGroupByDto>(
      UsageGroupNotifier.new,
    );

String? startIsoForUsageRange(UsageRangePreset preset, {DateTime? now}) {
  final localNow = (now ?? DateTime.now()).toLocal();
  final DateTime startUtc = switch (preset) {
    UsageRangePreset.today =>
      DateTime(localNow.year, localNow.month, localNow.day).toUtc(),
    UsageRangePreset.days7 => localNow.toUtc().subtract(
      const Duration(days: 7),
    ),
    UsageRangePreset.days30 => localNow.toUtc().subtract(
      const Duration(days: 30),
    ),
    UsageRangePreset.thisMonth =>
      DateTime(localNow.year, localNow.month, 1).toUtc(),
  };
  return startUtc.toIso8601String();
}

final usageSummaryProvider = FutureProvider<UsageSummaryReportDto>((ref) async {
  await ref.watch(coreStatusProvider.future);
  final repo = ref.watch(usageRepositoryProvider);
  final range = ref.watch(usageRangeProvider);
  final group = ref.watch(usageGroupProvider);
  return repo.querySummary(
    startTs: startIsoForUsageRange(range),
    groupBy: group,
  );
});

final chatUsageProvider = FutureProvider.autoDispose
    .family<ChatUsageReportDto, String>((ref, chatId) async {
      await ref.watch(coreStatusProvider.future);
      return ref.watch(usageRepositoryProvider).getChatUsage(chatId);
    });
