import 'package:dusk_tavern/src/rust/api/entities.dart' as rust_entities;
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Overridable Rust FFI gateway for the scoped regex sandbox.
///
/// The sandbox executes a single draft script against sample text inside the
/// Rust engine with hard safety budgets, so no regex evaluation ever runs in
/// the Dart/Flutter layer.
abstract class RegexSandboxGateway {
  Future<RegexTestResultDto> testScript({
    required RegexScriptDto script,
    required String sampleText,
    required RegexPlacementDto placement,
    required int depth,
  });
}

/// Production [RegexSandboxGateway] delegating 100% to Rust `dusk_core` via FRB.
class RustRegexSandboxGateway implements RegexSandboxGateway {
  const RustRegexSandboxGateway();

  @override
  Future<RegexTestResultDto> testScript({
    required RegexScriptDto script,
    required String sampleText,
    required RegexPlacementDto placement,
    required int depth,
  }) => rust_entities.testRegexScript(
    script: script,
    sampleText: sampleText,
    placement: placement,
    depth: depth,
  );
}

/// Overridable gateway provider for regex sandbox previews.
final regexSandboxGatewayProvider = Provider<RegexSandboxGateway>((ref) {
  return const RustRegexSandboxGateway();
});
