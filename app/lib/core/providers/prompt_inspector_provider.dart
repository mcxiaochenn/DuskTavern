/// Overridable Rust FFI gateway for the side-effect-free prompt preview used by
/// the real-time Prompt Inspector (`preview_chat_prompt`).
///
/// The inspector never assembles prompts in Dart: it forwards the current
/// session context to Rust and renders the returned [`PromptInspectionDto`].
library;

import 'package:dusk_tavern/src/rust/api/chat.dart' as rust_chat;
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Minimal gateway contract so widget tests can stub prompt previews.
abstract class PromptInspectorRepository {
  /// Returns a pure, side-effect-free inspection for the given session.
  Future<PromptInspectionDto> previewChatPrompt(PromptPreviewRequestDto req);
}

/// Production [PromptInspectorRepository] delegating 100% to Rust `dusk_core`.
class RustPromptInspectorRepository implements PromptInspectorRepository {
  const RustPromptInspectorRepository();

  @override
  Future<PromptInspectionDto> previewChatPrompt(PromptPreviewRequestDto req) =>
      rust_chat.previewChatPrompt(req: req);
}

/// Overridable repository provider for prompt inspection.
final promptInspectorRepositoryProvider = Provider<PromptInspectorRepository>(
  (ref) => const RustPromptInspectorRepository(),
);

/// Debounce window applied before refreshing the preview after input or
/// session changes, so typing never triggers a preview per keystroke.
final promptInspectorDebounceProvider = Provider<Duration>(
  (ref) => const Duration(milliseconds: 400),
);
