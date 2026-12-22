import 'package:dusk_tavern/core/router/adaptive_scaffold.dart';
import 'package:dusk_tavern/features/chat/chat_placeholder_screen.dart';
import 'package:dusk_tavern/features/gallery/gallery_placeholder_screen.dart';
import 'package:dusk_tavern/features/settings/settings_screen.dart';
import 'package:dusk_tavern/features/world_info/world_info_placeholder_screen.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Top-level route paths for DuskTavern.
abstract final class AppRoutes {
  static const gallery = '/gallery';
  static const chat = '/chat';
  static const worldInfo = '/world-info';
  static const settings = '/settings';
}

/// Builds the root [GoRouter] using a 4-branch indexed shell.
GoRouter createAppRouter({String initialLocation = AppRoutes.gallery}) {
  final rootNavigatorKey = GlobalKey<NavigatorState>(debugLabel: 'root');
  return GoRouter(
    navigatorKey: rootNavigatorKey,
    initialLocation: initialLocation,
    routes: <RouteBase>[
      StatefulShellRoute.indexedStack(
        builder: (context, state, navigationShell) {
          return AdaptiveScaffold(navigationShell: navigationShell);
        },
        branches: <StatefulShellBranch>[
          StatefulShellBranch(
            routes: <RouteBase>[
              GoRoute(
                path: AppRoutes.gallery,
                builder: (context, state) => const GalleryPlaceholderScreen(),
              ),
            ],
          ),
          StatefulShellBranch(
            routes: <RouteBase>[
              GoRoute(
                path: AppRoutes.chat,
                builder: (context, state) => const ChatPlaceholderScreen(),
              ),
            ],
          ),
          StatefulShellBranch(
            routes: <RouteBase>[
              GoRoute(
                path: AppRoutes.worldInfo,
                builder: (context, state) => const WorldInfoPlaceholderScreen(),
              ),
            ],
          ),
          StatefulShellBranch(
            routes: <RouteBase>[
              GoRoute(
                path: AppRoutes.settings,
                builder: (context, state) => const SettingsScreen(),
              ),
            ],
          ),
        ],
      ),
    ],
  );
}

/// Global router provider disposed automatically with its [ProviderScope].
final appRouterProvider = Provider<GoRouter>((ref) {
  final router = createAppRouter();
  ref.onDispose(router.dispose);
  return router;
});
