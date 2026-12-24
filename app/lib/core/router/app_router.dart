import 'package:dusk_tavern/core/router/adaptive_scaffold.dart';
import 'package:dusk_tavern/features/chat/chat_list_screen.dart';
import 'package:dusk_tavern/features/chat/chat_screen.dart';
import 'package:dusk_tavern/features/gallery/character_detail_screen.dart';
import 'package:dusk_tavern/features/gallery/gallery_screen.dart';
import 'package:dusk_tavern/features/personas/personas_screen.dart';
import 'package:dusk_tavern/features/settings/presets_screen.dart';
import 'package:dusk_tavern/features/settings/provider_profiles_screen.dart';
import 'package:dusk_tavern/features/settings/settings_screen.dart';
import 'package:dusk_tavern/features/world_info/world_info_editor_screen.dart';
import 'package:dusk_tavern/features/world_info/world_info_list_screen.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Top-level and nested route paths for DuskTavern.
abstract final class AppRoutes {
  static const gallery = '/gallery';
  static const chat = '/chat';
  static const worldInfo = '/world-info';
  static const settings = '/settings';
  static const settingsPersonas = '/settings/personas';
  static const settingsProviders = '/settings/providers';
  static const settingsPresets = '/settings/presets';

  static String galleryDetail(String charId) =>
      '$gallery/${Uri.encodeComponent(charId)}';

  static String chatDetail(String chatId) =>
      '$chat/${Uri.encodeComponent(chatId)}';

  static String worldInfoDetail(String bookId) =>
      '$worldInfo/${Uri.encodeComponent(bookId)}';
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
          final segments = state.uri.pathSegments;
          final isImmersiveChat =
              segments.length >= 2 &&
              segments.first == 'chat' &&
              segments[1].isNotEmpty;
          return AdaptiveScaffold(
            navigationShell: navigationShell,
            hideMobileBottomNav: isImmersiveChat,
          );
        },
        branches: <StatefulShellBranch>[
          StatefulShellBranch(
            routes: <RouteBase>[
              GoRoute(
                path: AppRoutes.gallery,
                builder: (context, state) => const GalleryScreen(),
                routes: <RouteBase>[
                  GoRoute(
                    path: ':charId',
                    builder: (context, state) {
                      final charId = state.pathParameters['charId'] ?? '';
                      return CharacterDetailScreen(
                        key: ValueKey<String>(charId),
                        characterId: charId,
                      );
                    },
                  ),
                ],
              ),
            ],
          ),
          StatefulShellBranch(
            routes: <RouteBase>[
              GoRoute(
                path: AppRoutes.chat,
                builder: (context, state) => const ChatListScreen(),
                routes: <RouteBase>[
                  GoRoute(
                    path: ':chatId',
                    builder: (context, state) {
                      final chatId = state.pathParameters['chatId'] ?? '';
                      return ChatScreen(
                        key: ValueKey<String>(chatId),
                        chatId: chatId,
                      );
                    },
                  ),
                ],
              ),
            ],
          ),
          StatefulShellBranch(
            routes: <RouteBase>[
              GoRoute(
                path: AppRoutes.worldInfo,
                builder: (context, state) => const WorldInfoListScreen(),
                routes: <RouteBase>[
                  GoRoute(
                    path: ':bookId',
                    builder: (context, state) {
                      final bookId = state.pathParameters['bookId'] ?? '';
                      return WorldInfoEditorScreen(
                        key: ValueKey<String>(bookId),
                        bookId: bookId,
                      );
                    },
                  ),
                ],
              ),
            ],
          ),
          StatefulShellBranch(
            routes: <RouteBase>[
              GoRoute(
                path: AppRoutes.settings,
                builder: (context, state) => const SettingsScreen(),
                routes: <RouteBase>[
                  GoRoute(
                    path: 'personas',
                    builder: (context, state) => const PersonasScreen(),
                  ),
                  GoRoute(
                    path: 'providers',
                    builder: (context, state) => const ProviderProfilesScreen(),
                  ),
                  GoRoute(
                    path: 'presets',
                    builder: (context, state) => const PresetsScreen(),
                  ),
                ],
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
