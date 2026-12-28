//! Dual-channel auto-update engine (`stable` SemVer, `dev` rolling `dev-latest`, reserved CDN spec).

pub mod github;
pub mod manifest;
pub mod mirror;

pub use github::{
    check_update, check_update_with_base, download_update, is_allowed_download_host, updates_dir,
    UpdateCheckRequest, UpdateCheckResult, UpdateDownloadProgress, DEFAULT_GITHUB_REPO,
};
pub use manifest::{
    is_update_available, parse_sha256_sums, select_asset_for_platform, UpdateAsset, UpdateChannel,
    UpdateManifest, UPDATE_MANIFEST_SCHEMA,
};
pub use mirror::{resolve_mirror_download_url, UpdateSource};

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio_util::sync::CancellationToken;

    #[test]
    fn version_comparison_guards_against_downgrade() {
        let (has, _) = is_update_available(UpdateChannel::Stable, "0.2.0", 120, "0.2.1", 110);
        assert!(!has, "must not downgrade build number");

        let (has2, _) = is_update_available(UpdateChannel::Stable, "0.2.0", 80, "0.2.1", 90);
        assert!(has2);

        let (has3, _) = is_update_available(UpdateChannel::Dev, "0.2.0", 80, "0.2.0-dev", 85);
        assert!(has3);

        let (has4, _) = is_update_available(UpdateChannel::Dev, "0.2.0", 85, "0.2.0-dev", 85);
        assert!(!has4);
    }

    #[test]
    fn download_host_whitelist_blocks_untrusted_origins() {
        assert!(is_allowed_download_host(
            "https://github.com/mcxiaochenn/DuskTavern/releases/download/v0.2.0/app.apk"
        )
        .is_ok());
        assert!(is_allowed_download_host("https://objects.githubusercontent.com/foo").is_ok());
        assert!(is_allowed_download_host("https://evil.example.com/app.apk").is_err());
        assert!(is_allowed_download_host("http://github.com/insecure.apk").is_err());
    }

    #[test]
    fn mirror_source_returns_unsupported() {
        let mirror = UpdateSource::Mirror {
            id: "test".to_owned(),
            name: "Test Mirror".to_owned(),
            api_base: None,
            download_url_template: "https://cdn.example.com/{origin_url}".to_owned(),
        };
        assert!(resolve_mirror_download_url(&mirror, "o", "r", "t", "a", "u").is_err());
    }

    #[tokio::test]
    async fn download_rejects_sha_mismatch_and_accepts_valid_payload() {
        let payload = b"hello dusk update apk payload";
        let valid_sha = {
            use sha2::{Digest, Sha256};
            hex::encode(Sha256::digest(payload))
        };

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 512];
                let _ = sock.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.write_all(payload).await;
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let bad_asset = UpdateAsset {
            platform: "android".to_owned(),
            arch: "arm64".to_owned(),
            name: "test.apk".to_owned(),
            size: payload.len() as u64,
            sha256: "0".repeat(64),
            download_url: format!("http://{addr}/test.apk"),
        };
        let err = download_update(
            dir.path(),
            &bad_asset,
            "0.2.0",
            CancellationToken::new(),
            None,
            false,
        )
        .await
        .expect_err("bad sha must fail");
        assert_eq!(err.code, crate::domain::DuskErrorCode::FormatCorrupted);

        let good_asset = UpdateAsset {
            sha256: valid_sha,
            ..bad_asset
        };
        let path = download_update(
            dir.path(),
            &good_asset,
            "0.2.0",
            CancellationToken::new(),
            None,
            false,
        )
        .await
        .expect("valid sha must succeed");
        assert_eq!(std::fs::read(path).unwrap(), payload);
    }
}
