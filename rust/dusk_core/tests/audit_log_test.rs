//! Unit & integration tests for the sanitized local audit log (`local/logs/`).

use dusk_core::domain::DuskErrorCode;
use dusk_core::storage::{
    sanitize_audit_text, sanitize_endpoint_host, AuditLogPolicy, AuditLogStore, AuditRecordInput,
};
use tempfile::TempDir;

const MS_PER_DAY: i64 = 86_400_000;

fn sample_input(category: &str, action: &str, summary: &str) -> AuditRecordInput {
    AuditRecordInput {
        category: category.to_owned(),
        action: action.to_owned(),
        target_id: Some("entity-1".to_owned()),
        summary: summary.to_owned(),
        changed_fields: vec!["name".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    }
}

#[test]
fn disabled_by_default_and_does_not_create_log_file() {
    let temp = TempDir::new().expect("temp dir");
    let store = AuditLogStore::open(temp.path()).expect("open audit store");

    let policy = store.get_policy().expect("get policy");
    assert!(!policy.enabled);

    let wrote = store
        .record(sample_input("character", "create", "新建角色"))
        .expect("record while disabled");
    assert!(!wrote);
    assert!(!temp.path().join("logs").join("audit_log.jsonl").exists());
}

#[test]
fn redacts_api_keys_bearer_tokens_and_url_credentials() {
    let raw = "Failed calling https://user:pass@api.example.com/v1?api_key=abc12345 with Bearer eyJhbGciOi.secret.token and key sk-ant-api03-verysecretvalue1234567890 plus AIzaSyB1234567890abcdefghijk";
    let sanitized = sanitize_audit_text(raw, 240);

    assert!(!sanitized.contains("user:pass"));
    assert!(!sanitized.contains("abc12345"));
    assert!(!sanitized.contains("eyJhbGciOi"));
    assert!(!sanitized.contains("sk-ant-api03"));
    assert!(!sanitized.contains("AIzaSyB123456"));
    assert!(sanitized.contains("[REDACTED]"));

    assert_eq!(
        sanitize_endpoint_host("https://user:pass@api.deepseek.com:8443/v1?key=secret"),
        "https://api.deepseek.com:8443"
    );
}

#[test]
fn prunes_by_retention_days_and_custom_max_entries() {
    let temp = TempDir::new().expect("temp dir");
    let store = AuditLogStore::open(temp.path()).expect("open store");

    // Enable without limits first to seed deterministic timestamps.
    store
        .update_policy(AuditLogPolicy {
            schema_version: 1,
            enabled: true,
            retention_days: None,
            max_entries: None,
        })
        .expect("enable unlimited");
    store.clear_logs().expect("clear policy seed entry");

    let base_ms: i64 = 1_766_000_000_000;
    // Write 10 entries: 4 old (40 days ago), 3 mid (10 days ago), 3 recent (1 day ago).
    for i in 0..4 {
        store
            .record_at(
                sample_input("character", "update", &format!("old-{i}")),
                base_ms - 40 * MS_PER_DAY + i,
            )
            .unwrap();
    }
    for i in 0..3 {
        store
            .record_at(
                sample_input("chat", "create", &format!("mid-{i}")),
                base_ms - 10 * MS_PER_DAY + i,
            )
            .unwrap();
    }
    for i in 0..3 {
        store
            .record_at(
                sample_input("preset", "update", &format!("recent-{i}")),
                base_ms - MS_PER_DAY + i,
            )
            .unwrap();
    }

    // 1. Apply 30-day retention (keeps mid + recent = 6 entries).
    store
        .update_policy(AuditLogPolicy {
            schema_version: 1,
            enabled: true,
            retention_days: Some(30),
            max_entries: None,
        })
        .unwrap();
    // Clear the auto-recorded policy entry? No, prune_at checks with explicit clock `base_ms`:
    let pruned_age = store.prune_at(base_ms).unwrap();
    assert_eq!(pruned_age.removed_count, 0); // update_policy used current wall clock which is > base_ms; let's re-seed cleanly below.

    // Re-seed with explicit timestamps relative to `base_ms` and test prune_at deterministically.
    store.clear_logs().unwrap();
    store
        .update_policy(AuditLogPolicy {
            schema_version: 1,
            enabled: true,
            retention_days: None,
            max_entries: None,
        })
        .unwrap();
    store.clear_logs().unwrap();

    for i in 0..4 {
        store
            .record_at(
                sample_input("character", "update", &format!("old-{i}")),
                base_ms - 40 * MS_PER_DAY + i,
            )
            .unwrap();
    }
    for i in 0..3 {
        store
            .record_at(
                sample_input("chat", "create", &format!("mid-{i}")),
                base_ms - 10 * MS_PER_DAY + i,
            )
            .unwrap();
    }
    for i in 0..3 {
        store
            .record_at(
                sample_input("preset", "update", &format!("recent-{i}")),
                base_ms - MS_PER_DAY + i,
            )
            .unwrap();
    }
    assert_eq!(store.list_logs(None, 100, 0).unwrap().total_count, 10);

    // Apply custom max_entries = 5 immediately (keeps newest 5 entries).
    store
        .update_policy(AuditLogPolicy {
            schema_version: 1,
            enabled: true,
            retention_days: None,
            max_entries: Some(5),
        })
        .unwrap();
    let page = store.list_logs(None, 100, 0).unwrap();
    assert_eq!(page.total_count, 5);
    // Newest entry is the policy update itself, followed by recent-2, recent-1, recent-0, mid-2.
    assert_eq!(page.entries[0].category, "log_policy");
    assert_eq!(page.entries[1].summary, "recent-2");
    assert_eq!(page.entries[4].summary, "mid-2");

    // Category filter & export JSONL.
    let preset_only = store.list_logs(Some("preset"), 50, 0).unwrap();
    assert_eq!(preset_only.total_count, 3);
    let exported = store.export_jsonl().unwrap();
    assert_eq!(exported.lines().count(), 5);

    // Validation rejects 0 max_entries / 0 retention_days.
    assert_eq!(
        store
            .update_policy(AuditLogPolicy {
                schema_version: 1,
                enabled: true,
                retention_days: Some(0),
                max_entries: None,
            })
            .unwrap_err()
            .code,
        DuskErrorCode::InvalidInput
    );
    assert_eq!(
        store
            .update_policy(AuditLogPolicy {
                schema_version: 1,
                enabled: true,
                retention_days: None,
                max_entries: Some(0),
            })
            .unwrap_err()
            .code,
        DuskErrorCode::InvalidInput
    );
}

#[test]
fn deterministic_age_pruning_drops_entries_older_than_7_days() {
    let temp = TempDir::new().expect("temp dir");
    let store = AuditLogStore::open(temp.path()).expect("open store");
    store
        .update_policy(AuditLogPolicy {
            schema_version: 1,
            enabled: true,
            retention_days: Some(7),
            max_entries: None,
        })
        .unwrap();
    store.clear_logs().unwrap();

    let now_ms: i64 = 1_800_000_000_000;
    // Directly test with `record_at`: first write old entries using older `now_ms`, then newer entry.
    store
        .record_at(
            sample_input("character", "create", "day-10"),
            now_ms - 10 * MS_PER_DAY,
        )
        .unwrap();
    store
        .record_at(
            sample_input("character", "create", "day-3"),
            now_ms - 3 * MS_PER_DAY,
        )
        .unwrap();
    // Adding a record at `now_ms` triggers automatic prune at `now_ms`, dropping `day-10`.
    store
        .record_at(sample_input("character", "create", "day-0"), now_ms)
        .unwrap();

    let page = store.list_logs(None, 50, 0).unwrap();
    assert_eq!(page.total_count, 2);
    assert_eq!(page.entries[0].summary, "day-0");
    assert_eq!(page.entries[1].summary, "day-3");
}
