import 'package:dusk_tavern/core/router/adaptive_scaffold.dart';
import 'package:dusk_tavern/design_system/motion/dusk_page_transitions.dart';
import 'package:dusk_tavern/features/chat/chat_list_screen.dart';
import 'package:dusk_tavern/features/chat/chat_screen.dart';
import 'package:dusk_tavern/features/gallery/character_detail_screen.dart';
import 'package:dusk_tavern/features/gallery/character_editor_screen.dart';
import 'package:dusk_tavern/features/gallery/gallery_screen.dart';
import 'package:dusk_tavern/features/personas/personas_screen.dart';
import 'package:dusk_tavern/features/settings/about_screen.dart';
import 'package:dusk_tavern/features/settings/appearance/appearance_hub_screen.dart';
import 'package:dusk_tavern/features/settings/appearance/background_settings_screen.dart';
import 'package:dusk_tavern/features/settings/appearance/glass_settings_screen.dart';
import 'package:dusk_tavern/features/settings/appearance/icon_settings_screen.dart';
import 'package:dusk_tavern/features/settings/appearance/motion_settings_screen.dart';
import 'package:dusk_tavern/features/settings/appearance/theme_settings_screen.dart';
import 'package:dusk_tavern/features/settings/appearance/typography_settings_screen.dart';
import 'package:dusk_tavern/features/settings/audit_log_screen.dart';
import 'package:dusk_tavern/features/settings/backup/backup_screen.dart';
import 'package:dusk_tavern/features/settings/developer_options_screen.dart';
import 'package:dusk_tavern/features/settings/presets_screen.dart';
import 'package:dusk_tavern/features/settings/provider_profiles_screen.dart';
import 'package:dusk_tavern/features/settings/settings_screen.dart';
import 'package:dusk_tavern/features/settings/storage/storage_screen.dart';
import 'package:dusk_tavern/features/settings/sync/conflict_center_screen.dart';
import 'package:dusk_tavern/features/settings/sync/sync_settings_screen.dart';
import 'package:dusk_tavern/features/settings/update/update_screen.dart';
import 'package:dusk_tavern/features/settings/usage/pricing_rules_screen.dart';
import 'package:dusk_tavern/features/settings/usage/usage_screen.dart';
import 'package:dusk_tavern/features/world_info/world_info_editor_screen.dart';
import 'package:dusk_tavern/features/world_info/world_info_list_screen.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Top-level and nested route paths for DuskTavern.
abstract final class AppRoutes {
  static const gallery = '/gallery';
  static const galleryNew = '/gallery/new';
  static const chat = '/chat';
  static const worldInfo = '/world-info';
  static const settings = '/settings';
  static const settingsPersonas = '/settings/personas';
  static const settingsProviders = '/settings/providers';
  static const settingsPresets = '/settings/presets';
  static const settingsAppearance = '/settings/appearance';
  static const appearanceTheme = '/settings/appearance/theme';
  static const appearanceBackground = '/settings/appearance/background';
  static const appearanceGlass = '/settings/appearance/glass';
  static const appearanceTypography = '/settings/appearance/typography';
  static const appearanceMotion = '/settings/appearance/motion';
  static const appearanceIcon = '/settings/appearance/icon';
  static const settingsUsage = '/settings/usage';
  static const usagePricing = '/settings/usage/pricing';
  static const settingsBackup = '/settings/backup';
  static const settingsSync = '/settings/sync';
  static const settingsSyncConflicts = '/settings/sync/conflicts';
  static const settingsStorage = '/settings/storage';
  static const settingsUpdate = '/settings/update';
  static const settingsLogs = '/settings/logs';
  static const settingsAbout = '/settings/about';
  static const settingsDeveloper = '/settings/developer';

  static String galleryDetail(String charId) =>
      '$gallery/${Uri.encodeComponent(charId)}';

  static String galleryEdit(String charId) =>
      '$gallery/${Uri.encodeComponent(charId)}/edit';

  static String chatDetail(String chatId) =>
      '$chat/${Uri.encodeComponent(chatId)}';

  static String groupChatDetail(String groupId) =>
      '$chat/group/${Uri.encodeComponent(groupId)}';

  static String worldInfoDetail(String bookId) =>
      '$worldInfo/${Uri.encodeComponent(bookId)}';
}

/// Builds the root [GoRouter] using a 4-branch indexed shell.
GoRouter createAppRouter({String initialLocation = AppRoutes.gallery}) {
  final rootNavigatorKey = GlobalKey<NavigatorState>(debugLabel: 'root');
  final branchNavigatorKeys = <GlobalKey<NavigatorState>>[
    GlobalKey<NavigatorState>(debugLabel: 'branch_gallery'),
    GlobalKey<NavigatorState>(debugLabel: 'branch_chat'),
    GlobalKey<NavigatorState>(debugLabel: 'branch_world_info'),
    GlobalKey<NavigatorState>(debugLabel: 'branch_settings'),
  ];
  return GoRouter(
    navigatorKey: rootNavigatorKey,
    initialLocation: initialLocation,
    routes: <RouteBase>[
      StatefulShellRoute.indexedStack(
        builder: (context, state, navigationShell) {
          final segments = state.uri.pathSegments;
          final isSubPage = segments.length >= 2;
          return AdaptiveScaffold(
            navigationShell: navigationShell,
            branchNavigatorKeys: branchNavigatorKeys,
            currentUriPath: state.uri.path,
            hideMobileBottomNav: isSubPage,
          );
        },
        branches: <StatefulShellBranch>[
          StatefulShellBranch(
            navigatorKey: branchNavigatorKeys[0],
            routes: <RouteBase>[
              GoRoute(
                path: AppRoutes.gallery,
                builder: (context, state) => const GalleryScreen(),
                routes: <RouteBase>[
                  GoRoute(
                    path: 'new',
                    pageBuilder:
                        (context, state) => buildDuskModalPage(
                          key: state.pageKey,
                          child: const CharacterEditorScreen(),
                        ),
                  ),
                  GoRoute(
                    path: ':charId',
                    builder: (context, state) {
                      final charId = state.pathParameters['charId'] ?? '';
                      return CharacterDetailScreen(
                        key: ValueKey<String>(charId),
                        characterId: charId,
                      );
                    },
                    routes: <RouteBase>[
                      GoRoute(
                        path: 'edit',
                        pageBuilder: (context, state) {
                          final charId = state.pathParameters['charId'] ?? '';
                          return buildDuskModalPage(
                            key: state.pageKey,
                            child: CharacterEditorScreen(
                              key: ValueKey<String>('edit_$charId'),
                              characterId: charId,
                            ),
                          );
                        },
                      ),
                    ],
                  ),
                ],
              ),
            ],
          ),
          StatefulShellBranch(
            navigatorKey: branchNavigatorKeys[1],
            routes: <RouteBase>[
              GoRoute(
                path: AppRoutes.chat,
                builder: (context, state) => const ChatListScreen(),
                routes: <RouteBase>[
                  GoRoute(
                    path: 'group/:groupId',
                    builder: (context, state) {
                      final groupId = state.pathParameters['groupId'] ?? '';
                      return GroupChatScreen(
                        key: ValueKey<String>(groupId),
                        groupId: groupId,
                      );
                    },
                  ),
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
            navigatorKey: branchNavigatorKeys[2],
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
            navigatorKey: branchNavigatorKeys[3],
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
                  GoRoute(
                    path: 'appearance',
                    builder: (context, state) => const AppearanceHubScreen(),
                    routes: <RouteBase>[
                      GoRoute(
                        path: 'theme',
                        builder:
                            (context, state) => const ThemeSettingsScreen(),
                      ),
                      GoRoute(
                        path: 'background',
                        builder:
                            (context, state) =>
                                const BackgroundSettingsScreen(),
                      ),
                      GoRoute(
                        path: 'glass',
                        builder:
                            (context, state) => const GlassSettingsScreen(),
                      ),
                      GoRoute(
                        path: 'typography',
                        builder:
                            (context, state) =>
                                const TypographySettingsScreen(),
                      ),
                      GoRoute(
                        path: 'motion',
                        builder:
                            (context, state) => const MotionSettingsScreen(),
                      ),
                      GoRoute(
                        path: 'icon',
                        builder: (context, state) => const IconSettingsScreen(),
                      ),
                    ],
                  ),
                  GoRoute(
                    path: 'usage',
                    builder: (context, state) => const UsageScreen(),
                    routes: <RouteBase>[
                      GoRoute(
                        path: 'pricing',
                        builder: (context, state) => const PricingRulesScreen(),
                      ),
                    ],
                  ),
                  GoRoute(
                    path: 'backup',
                    builder: (context, state) => const BackupScreen(),
                  ),
                  GoRoute(
                    path: 'sync',
                    builder: (context, state) => const SyncSettingsScreen(),
                    routes: <RouteBase>[
                      GoRoute(
                        path: 'conflicts',
                        builder:
                            (context, state) => const ConflictCenterScreen(),
                      ),
                    ],
                  ),
                  GoRoute(
                    path: 'storage',
                    builder: (context, state) => const StorageScreen(),
                  ),
                  GoRoute(
                    path: 'update',
                    builder: (context, state) => const UpdateScreen(),
                  ),
                  GoRoute(
                    path: 'logs',
                    builder: (context, state) => const AuditLogScreen(),
                  ),
                  GoRoute(
                    path: 'about',
                    builder: (context, state) => const AboutScreen(),
                  ),
                  GoRoute(
                    path: 'developer',
                    builder: (context, state) => const DeveloperOptionsScreen(),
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
