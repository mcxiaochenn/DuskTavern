//! Tests for `SyncBackend` path safety, E2EE v0.4 block gate, and 4-step live CAS probing.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use dusk_core::domain::common::{DuskError, DuskErrorCode};
use dusk_core::storage::vault::VaultMeta;
use dusk_core::sync::{
    decode_payload, encode_payload, ensure_plaintext_vault_compatible, is_strong_etag,
    normalize_remote_path, normalize_remote_prefix, probe_backend_capabilities, BoxFuture,
    PutCondition, RemoteObjectMeta, SyncBackend, SyncBackendError, SyncConcurrencyMode,
    ENVELOPE_MAGIC_V1,
};

#[derive(Clone, Default)]
struct MockBehavior {
    weak_etag: bool,
    static_etag: bool,
    ignore_if_none_match: bool,
    reject_conditional_headers: bool,
    ignore_if_match: bool,
    read_only: bool,
    fail_auth_on_list: bool,
    fail_step4_network: bool,
}

#[derive(Default)]
struct MockState {
    objects: BTreeMap<String, (Vec<u8>, String)>,
    next_ver: u64,
    put_calls: usize,
}

#[derive(Clone)]
struct MockSyncBackend {
    behavior: MockBehavior,
    state: Arc<Mutex<MockState>>,
}

impl MockSyncBackend {
    fn new(behavior: MockBehavior) -> Self {
        Self {
            behavior,
            state: Arc::new(Mutex::new(MockState::default())),
        }
    }

    fn contains(&self, path: &str) -> bool {
        self.state.lock().unwrap().objects.contains_key(path)
    }
}

impl SyncBackend for MockSyncBackend {
    fn list(&self, prefix: &str) -> BoxFuture<'_, Result<Vec<RemoteObjectMeta>, DuskError>> {
        let behavior = self.behavior.clone();
        let state = self.state.clone();
        let prefix = prefix.to_owned();
        Box::pin(async move {
            if behavior.fail_auth_on_list {
                return Err(SyncBackendError::AuthFailed {
                    detail: "invalid credentials".to_owned(),
                }
                .into());
            }
            let guard = state.lock().unwrap();
            let items = guard
                .objects
                .iter()
                .filter(|(k, _)| k.starts_with(&prefix))
                .map(|(k, (bytes, etag))| RemoteObjectMeta {
                    path: k.clone(),
                    etag: Some(etag.clone()),
                    size_bytes: bytes.len() as u64,
                    last_modified: None,
                })
                .collect();
            Ok(items)
        })
    }

    fn head(&self, path: &str) -> BoxFuture<'_, Result<Option<RemoteObjectMeta>, DuskError>> {
        let state = self.state.clone();
        let path = path.to_owned();
        Box::pin(async move {
            let guard = state.lock().unwrap();
            Ok(guard
                .objects
                .get(&path)
                .map(|(bytes, etag)| RemoteObjectMeta {
                    path,
                    etag: Some(etag.clone()),
                    size_bytes: bytes.len() as u64,
                    last_modified: None,
                }))
        })
    }

    fn get(&self, path: &str) -> BoxFuture<'_, Result<Vec<u8>, DuskError>> {
        let state = self.state.clone();
        let path = path.to_owned();
        Box::pin(async move {
            let guard = state.lock().unwrap();
            guard
                .objects
                .get(&path)
                .map(|(b, _)| b.clone())
                .ok_or_else(|| SyncBackendError::NotFound { path }.into())
        })
    }

    fn put(
        &self,
        path: &str,
        bytes: Vec<u8>,
        condition: PutCondition,
    ) -> BoxFuture<'_, Result<RemoteObjectMeta, DuskError>> {
        let behavior = self.behavior.clone();
        let state = self.state.clone();
        let path = path.to_owned();
        Box::pin(async move {
            if behavior.read_only {
                return Err(SyncBackendError::ReadOnly {
                    detail: "write permission denied".to_owned(),
                }
                .into());
            }
            if behavior.fail_auth_on_list {
                return Err(SyncBackendError::AuthFailed {
                    detail: "invalid credentials".to_owned(),
                }
                .into());
            }
            if behavior.reject_conditional_headers && condition != PutCondition::Unconditional {
                return Err(SyncBackendError::UnsupportedCondition {
                    detail: "HTTP 400 conditional headers not implemented".to_owned(),
                }
                .into());
            }

            let mut guard = state.lock().unwrap();
            guard.put_calls += 1;

            match condition {
                PutCondition::Unconditional => {}
                PutCondition::IfNoneMatchAny => {
                    if !behavior.ignore_if_none_match && guard.objects.contains_key(&path) {
                        return Err(SyncBackendError::PreconditionFailed {
                            detail: "object already exists".to_owned(),
                        }
                        .into());
                    }
                }
                PutCondition::IfMatch(expected) => {
                    let current = guard.objects.get(&path).map(|(_, e)| e.as_str());
                    if !behavior.ignore_if_match && current != Some(expected.as_str()) {
                        return Err(SyncBackendError::PreconditionFailed {
                            detail: "etag mismatch".to_owned(),
                        }
                        .into());
                    }
                    if behavior.fail_step4_network {
                        return Err(SyncBackendError::Network {
                            detail: "simulated reset".to_owned(),
                            retryable: true,
                        }
                        .into());
                    }
                }
            }

            let etag = if behavior.static_etag {
                "\"static-etag\"".to_owned()
            } else {
                guard.next_ver += 1;
                if behavior.weak_etag {
                    format!("W/\"v{}\"", guard.next_ver)
                } else {
                    format!("\"v{}\"", guard.next_ver)
                }
            };
            let size_bytes = bytes.len() as u64;
            guard.objects.insert(path.clone(), (bytes, etag.clone()));
            Ok(RemoteObjectMeta {
                path,
                etag: Some(etag),
                size_bytes,
                last_modified: None,
            })
        })
    }

    fn delete(
        &self,
        path: &str,
        expected_etag: Option<&str>,
    ) -> BoxFuture<'_, Result<(), DuskError>> {
        let state = self.state.clone();
        let path = path.to_owned();
        let expected_etag = expected_etag.map(str::to_owned);
        Box::pin(async move {
            let mut guard = state.lock().unwrap();
            if let Some(expected) = expected_etag {
                let current = guard.objects.get(&path).map(|(_, e)| e.as_str());
                if current != Some(expected.as_str()) {
                    return Err(SyncBackendError::PreconditionFailed {
                        detail: "delete etag mismatch".to_owned(),
                    }
                    .into());
                }
            }
            guard.objects.remove(&path);
            Ok(())
        })
    }
}

#[tokio::test]
async fn probe_native_cas_succeeds_and_cleans_up_probe_object() {
    let backend = MockSyncBackend::new(MockBehavior::default());
    let report = probe_backend_capabilities(&backend, "a1b2c3d4")
        .await
        .expect("probe should succeed");

    assert!(report.supports_strong_etag);
    assert!(report.supports_if_none_match);
    assert!(report.supports_if_match);
    assert_eq!(report.recommended_mode, SyncConcurrencyMode::NativeCas);
    assert!(!backend.contains("vault/meta/.cas_probe.a1b2c3d4"));
}

#[tokio::test]
async fn probe_downgrades_on_weak_etag_and_static_etag() {
    assert!(!is_strong_etag(""));
    assert!(!is_strong_etag("W/\"abc\""));
    assert!(!is_strong_etag("w/\"abc\""));
    assert!(is_strong_etag("\"abc\""));

    let weak = MockSyncBackend::new(MockBehavior {
        weak_etag: true,
        ..MockBehavior::default()
    });
    let r_weak = probe_backend_capabilities(&weak, "dev1").await.unwrap();
    assert!(!r_weak.supports_strong_etag);
    assert_eq!(
        r_weak.recommended_mode,
        SyncConcurrencyMode::ImmutableManifestLog
    );
    assert!(!weak.contains("vault/meta/.cas_probe.dev1"));

    let static_etag = MockSyncBackend::new(MockBehavior {
        static_etag: true,
        ..MockBehavior::default()
    });
    let r_static = probe_backend_capabilities(&static_etag, "dev2")
        .await
        .unwrap();
    assert!(!r_static.supports_if_match);
    assert_eq!(
        r_static.recommended_mode,
        SyncConcurrencyMode::ImmutableManifestLog
    );
    assert!(!static_etag.contains("vault/meta/.cas_probe.dev2"));
}

#[tokio::test]
async fn probe_downgrades_when_if_none_match_ignored_or_rejected_like_oss() {
    let ignore_inm = MockSyncBackend::new(MockBehavior {
        ignore_if_none_match: true,
        ..MockBehavior::default()
    });
    let r1 = probe_backend_capabilities(&ignore_inm, "dev3")
        .await
        .unwrap();
    assert!(!r1.supports_if_none_match);
    assert_eq!(
        r1.recommended_mode,
        SyncConcurrencyMode::ImmutableManifestLog
    );
    assert!(!ignore_inm.contains("vault/meta/.cas_probe.dev3"));

    let oss = MockSyncBackend::new(MockBehavior {
        reject_conditional_headers: true,
        ..MockBehavior::default()
    });
    let r2 = probe_backend_capabilities(&oss, "dev4").await.unwrap();
    assert!(!r2.supports_if_none_match);
    assert!(!r2.supports_if_match);
    assert_eq!(
        r2.recommended_mode,
        SyncConcurrencyMode::ImmutableManifestLog
    );
    assert!(!oss.contains("vault/meta/.cas_probe.dev4"));
}

#[tokio::test]
async fn probe_catches_server_ignoring_stale_if_match_and_handles_read_only_and_cleanup() {
    let ignore_im = MockSyncBackend::new(MockBehavior {
        ignore_if_match: true,
        ..MockBehavior::default()
    });
    let r1 = probe_backend_capabilities(&ignore_im, "dev5")
        .await
        .unwrap();
    assert!(!r1.supports_if_match);
    assert_eq!(
        r1.recommended_mode,
        SyncConcurrencyMode::ImmutableManifestLog
    );
    assert!(!ignore_im.contains("vault/meta/.cas_probe.dev5"));

    let ro = MockSyncBackend::new(MockBehavior {
        read_only: true,
        ..MockBehavior::default()
    });
    let r_ro = probe_backend_capabilities(&ro, "dev6").await.unwrap();
    assert_eq!(
        r_ro.recommended_mode,
        SyncConcurrencyMode::SingleWriterReadOnly
    );

    let bad_auth = MockSyncBackend::new(MockBehavior {
        fail_auth_on_list: true,
        ..MockBehavior::default()
    });
    let err_auth = probe_backend_capabilities(&bad_auth, "dev7")
        .await
        .expect_err("bad auth must not masquerade as read-only");
    assert_eq!(err_auth.code, DuskErrorCode::AuthFailed);

    // Network error in Step 4 must still clean up temporary probe artifact.
    let net_fail = MockSyncBackend::new(MockBehavior {
        fail_step4_network: true,
        ..MockBehavior::default()
    });
    let err_net = probe_backend_capabilities(&net_fail, "dev8")
        .await
        .expect_err("step 4 network error must propagate");
    assert_eq!(err_net.code, DuskErrorCode::NetworkUnreachable);
    assert!(!net_fail.contains("vault/meta/.cas_probe.dev8"));
}

#[test]
fn envelope_allows_plaintext_v0_and_blocks_v04_e2ee_and_dske1() {
    let plain_meta = VaultMeta::new_default();
    assert!(ensure_plaintext_vault_compatible(&plain_meta).is_ok());

    let raw = b"{\"hello\":\"world\"}";
    assert_eq!(encode_payload(0, raw).unwrap(), raw);
    assert_eq!(decode_payload(0, raw).unwrap(), raw);

    let mut enabled_meta = VaultMeta::new_default();
    enabled_meta.encryption.enabled = true;
    assert_eq!(
        ensure_plaintext_vault_compatible(&enabled_meta)
            .unwrap_err()
            .code,
        DuskErrorCode::FormatUnsupported
    );

    let mut v1_meta = VaultMeta::new_default();
    v1_meta.encryption.envelope_version = 1;
    assert_eq!(
        ensure_plaintext_vault_compatible(&v1_meta)
            .unwrap_err()
            .code,
        DuskErrorCode::FormatUnsupported
    );

    assert_eq!(
        encode_payload(1, raw).unwrap_err().code,
        DuskErrorCode::FormatUnsupported
    );
    assert_eq!(
        decode_payload(1, raw).unwrap_err().code,
        DuskErrorCode::FormatUnsupported
    );

    let mut dske1 = ENVELOPE_MAGIC_V1.to_vec();
    dske1.extend_from_slice(b"ciphertext...");
    let err = decode_payload(0, &dske1).unwrap_err();
    assert_eq!(err.code, DuskErrorCode::FormatUnsupported);
    assert_eq!(err.message_key, "error.sync.e2ee_not_supported_yet");
}

#[test]
fn remote_path_normalization_enforces_safety_rules() {
    assert_eq!(
        normalize_remote_path("/vault//characters/abc.json/").unwrap(),
        "vault/characters/abc.json"
    );
    assert_eq!(normalize_remote_prefix("/").unwrap(), "");
    assert_eq!(
        normalize_remote_prefix("/vault/meta/").unwrap(),
        "vault/meta"
    );

    for bad in ["", "/", "../secret", "vault/./a", "a\\b", "C:/x", "a\0b"] {
        assert!(
            normalize_remote_path(bad).is_err(),
            "expected invalid path rejection for {bad:?}"
        );
    }
}
