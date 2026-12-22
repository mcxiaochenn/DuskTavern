import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Root application widget wired with Dusklight Glass and `go_router`.
class DuskTavernApp extends ConsumerWidget {
  const DuskTavernApp({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    // Trigger idempotent Rust core initialization at startup regardless of
    // which route is opened first (see docs/ARCHITECTURE.md §4.1).
    ref.listen<AsyncValue<CoreStatus>>(coreStatusProvider, (_, _) {});
    final appearance = ref.watch(appearanceProvider);
    final router = ref.watch(appRouterProvider);

    return MaterialApp.router(
      title: 'DuskTavern',
      debugShowCheckedModeBanner: false,
      theme: DuskTheme.light(),
      darkTheme: DuskTheme.dark(),
      themeMode: appearance.themeMode,
      routerConfig: router,
    );
  }
}
