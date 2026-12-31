//! Dual-channel, dual-route auto-update engine (`stable` SemVer, `dev` rolling builds;
//! `github` official releases & configurable `pages_mirror` such as EdgeOne Pages).

pub mod github;
pub mod manifest;
pub mod mirror;

pub use github::{
    check_update, check_update_from_pages_mirror, check_update_with_base, download_update,
    is_allowed_download_host, is_allowed_download_host_with_mirror, updates_dir,
    UpdateCheckRequest, UpdateCheckResult, UpdateDownloadProgress, DEFAULT_GITHUB_REPO,
};
pub use manifest::{
    is_update_available, parse_sha256_sums, resolve_asset_url, select_asset_for_platform,
    PagesUpdatesIndex, UpdateAsset, UpdateAssetPart, UpdateChannel, UpdateManifest,
    PAGES_UPDATES_SCHEMA, UPDATE_MANIFEST_SCHEMA,
};
pub use mirror::{is_allowed_mirror_download_url, normalize_mirror_base_url, UpdateSource};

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

        let (has_same_ver_newer_build, _) =
            is_update_available(UpdateChannel::Stable, "0.2.0", 80, "0.2.0", 85);
        assert!(
            has_same_ver_newer_build,
            "stable must compare build when semver equal"
        );

        let (has_pre, _) =
            is_update_available(UpdateChannel::Stable, "0.2.0", 80, "0.3.0-rc.1", 95);
        assert!(!has_pre, "stable must ignore remote prereleases");

        let (has3, _) = is_update_available(UpdateChannel::Dev, "0.2.0", 80, "0.2.0-dev", 85);
        assert!(has3);

        let (has4, _) = is_update_available(UpdateChannel::Dev, "0.2.0", 85, "0.2.0-dev", 85);
        assert!(!has4);

        let (has_dev_downgrade, _) =
            is_update_available(UpdateChannel::Dev, "0.3.0", 0, "0.2.0", 90);
        assert!(
            !has_dev_downgrade,
            "dev channel must not offer lower semver even when local_build is 0"
        );
    }

    #[test]
    fn download_host_whitelist_blocks_untrusted_origins_and_allows_configured_mirror() {
        assert!(is_allowed_download_host(
            "https://github.com/mcxiaochenn/DuskTavern/releases/download/v0.2.0/app.apk"
        )
        .is_ok());
        assert!(is_allowed_download_host("https://objects.githubusercontent.com/foo").is_ok());
        assert!(
            is_allowed_download_host("https://release-assets.githubusercontent.com/foo").is_ok()
        );
        assert!(is_allowed_download_host(
            "https://github.com/attacker/evil/releases/download/v1.0.0/app.apk"
        )
        .is_err());
        assert!(is_allowed_download_host("https://raw.githubusercontent.com/a/b/c.apk").is_err());
        assert!(is_allowed_download_host("https://evil.example.com/app.apk").is_err());
        assert!(is_allowed_download_host("http://github.com/insecure.apk").is_err());

        let mirror = normalize_mirror_base_url("https://dusktavern.mcxiaochen.top/", true).unwrap();
        assert!(is_allowed_download_host_with_mirror(
            "https://dusktavern.mcxiaochen.top/files/stable/DuskTavern-v0.2.0-android-arm64.apk",
            Some(&mirror),
            true,
        )
        .is_ok());
        // Must reject paths outside `/files/` or on a different domain
        assert!(is_allowed_download_host_with_mirror(
            "https://dusktavern.mcxiaochen.top/other/app.apk",
            Some(&mirror),
            true,
        )
        .is_err());
        assert!(is_allowed_download_host_with_mirror(
            "https://evil.mcxiaochen.top/files/stable/app.apk",
            Some(&mirror),
            true,
        )
        .is_err());
    }

    #[test]
    fn mirror_base_url_validation_rejects_insecure_and_private_hosts() {
        assert!(normalize_mirror_base_url("https://dusktavern.mcxiaochen.top/", true).is_ok());
        assert!(normalize_mirror_base_url("https://example.org/dusk", true).is_ok());
        assert!(normalize_mirror_base_url("http://dusktavern.mcxiaochen.top", true).is_err());
        assert!(normalize_mirror_base_url("https://127.0.0.1", true).is_err());
        assert!(normalize_mirror_base_url("https://[::1]", true).is_err());
        assert!(normalize_mirror_base_url("https://[::ffff:127.0.0.1]", true).is_err());
        assert!(normalize_mirror_base_url("https://[::ffff:10.0.0.1]", true).is_err());
        assert!(normalize_mirror_base_url("https://localhost", true).is_err());
        assert!(normalize_mirror_base_url("https://user:pass@example.org", true).is_err());
        assert!(normalize_mirror_base_url("https://example.org:8443", true).is_err());
        assert!(normalize_mirror_base_url("", true).is_err());
    }

    #[test]
    fn relative_asset_url_resolves_against_configurable_domain() {
        assert_eq!(
            resolve_asset_url(
                "https://dusktavern.mcxiaochen.top/",
                "files/stable/DuskTavern-v0.2.0-android-arm64.apk"
            ),
            "https://dusktavern.mcxiaochen.top/files/stable/DuskTavern-v0.2.0-android-arm64.apk"
        );
        assert_eq!(
            resolve_asset_url(
                "https://alt.example.net/dusk",
                "./files/dev/DuskTavern-ci-android-arm64.apk"
            ),
            "https://alt.example.net/dusk/files/dev/DuskTavern-ci-android-arm64.apk"
        );
        assert_eq!(
            resolve_asset_url(
                "https://dusktavern.mcxiaochen.top",
                "https://github.com/mcxiaochenn/DuskTavern/releases/download/v0.2.0/app.apk"
            ),
            "https://github.com/mcxiaochenn/DuskTavern/releases/download/v0.2.0/app.apk"
        );
    }

    #[tokio::test]
    async fn pages_mirror_check_parses_updates_json_and_resolves_urls() {
        let payload_body = serde_json::json!({
            "schema": 2,
            "updated_at": "2026-12-29T06:00:00Z",
            "channels": {
                "stable": {
                    "schema": 1,
                    "channel": "stable",
                    "version": "0.3.0",
                    "build": 120,
                    "git_sha": "abc1234",
                    "tag": "v0.3.0",
                    "published_at": "2026-12-29T06:00:00Z",
                    "notes": "New release",
                    "html_url": "",
                    "assets": [
                        {
                            "platform": "android",
                            "arch": "arm64",
                            "name": "DuskTavern-v0.3.0-android-arm64.apk",
                            "size": 1024,
                            "sha256": "a".repeat(64),
                            "download_url": "files/stable/DuskTavern-v0.3.0-android-arm64.apk"
                        }
                    ]
                }
            }
        })
        .to_string();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload_body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.write_all(payload_body.as_bytes()).await;
        });

        let base = format!("http://{addr}");
        let req = UpdateCheckRequest {
            channel: UpdateChannel::Stable,
            local_version: "0.2.0".to_owned(),
            local_build: 80,
            platform: "android".to_owned(),
            arch: "arm64".to_owned(),
            source: UpdateSource::PagesMirror {
                base_url: base.clone(),
            },
            github_repo: None,
        };
        let res = check_update_from_pages_mirror(&base, &req, false)
            .await
            .expect("pages mirror check must succeed");
        assert!(res.has_update);
        let asset = res.selected_asset.expect("android asset must match");
        assert_eq!(
            asset.download_url,
            format!("{base}/files/stable/DuskTavern-v0.3.0-android-arm64.apk")
        );
        assert_eq!(res.latest.unwrap().html_url, format!("{base}/"));
    }

    fn sample_asset(platform: &str, name: &str) -> UpdateAsset {
        UpdateAsset {
            platform: platform.to_owned(),
            arch: "x64".to_owned(),
            name: name.to_owned(),
            size: 1024,
            sha256: "a".repeat(64),
            download_url: format!("https://example.invalid/{name}"),
            parts: Vec::new(),
        }
    }

    #[test]
    fn select_asset_prefers_portable_archive_regardless_of_manifest_order() {
        let zip = sample_asset("windows", "DuskTavern-v0.3.0-windows-x64.zip");
        let setup = sample_asset("windows", "DuskTavern-v0.3.0-windows-x64-setup.exe");
        let tar = sample_asset("linux", "DuskTavern-v0.3.0-linux-x64.tar.gz");
        let appimage = sample_asset("linux", "DuskTavern-v0.3.0-linux-x86_64.AppImage");

        let forward = vec![zip.clone(), setup.clone(), tar.clone(), appimage.clone()];
        let reversed = vec![appimage, tar, setup, zip];

        for assets in [forward, reversed] {
            let win = select_asset_for_platform(&assets, "windows", "x64");
            let lin = select_asset_for_platform(&assets, "linux", "x64");
            let win = win.expect("windows asset must match");
            let lin = lin.expect("linux asset must match");
            assert_eq!(win.name, "DuskTavern-v0.3.0-windows-x64.zip");
            assert_eq!(lin.name, "DuskTavern-v0.3.0-linux-x64.tar.gz");
        }
    }

    #[test]
    fn select_asset_falls_back_to_installer_or_unknown_form_when_alone() {
        let setup = sample_asset("windows", "DuskTavern-v0.3.0-windows-x64-setup.exe");
        let only_setup = vec![setup];
        let picked = select_asset_for_platform(&only_setup, "windows", "x64");
        let picked = picked.expect("installer must be selectable when it is the only asset");
        assert_eq!(picked.name, "DuskTavern-v0.3.0-windows-x64-setup.exe");

        let unknown = sample_asset("windows", "DuskTavern-v0.3.0-windows-x64.msix");
        let only_unknown = vec![unknown];
        let other_form = select_asset_for_platform(&only_unknown, "windows", "x64");
        let other_form = other_form.expect("unknown packaging form must still be selectable");
        assert_eq!(other_form.name, "DuskTavern-v0.3.0-windows-x64.msix");

        let other_platform = select_asset_for_platform(&only_setup, "android", "arm64");
        assert!(other_platform.is_none(), "other platforms must not match");
    }

    #[tokio::test]
    async fn download_rejects_empty_checksum_and_traversal_asset_name() {
        let dir = tempfile::tempdir().unwrap();
        let missing_sha = UpdateAsset {
            platform: "android".to_owned(),
            arch: "arm64".to_owned(),
            name: "test.apk".to_owned(),
            size: 16,
            sha256: String::new(),
            download_url: "http://127.0.0.1:9/test.apk".to_owned(),
            parts: Vec::new(),
        };
        let err = download_update(
            dir.path(),
            &missing_sha,
            "0.2.0",
            CancellationToken::new(),
            None,
            false,
            None,
        )
        .await
        .expect_err("empty sha256 must fail immediately");
        assert_eq!(err.code, crate::domain::DuskErrorCode::FormatCorrupted);

        let traversal_name = UpdateAsset {
            name: "../../evil.apk".to_owned(),
            sha256: "a".repeat(64),
            ..missing_sha
        };
        let err2 = download_update(
            dir.path(),
            &traversal_name,
            "0.2.0",
            CancellationToken::new(),
            None,
            false,
            None,
        )
        .await
        .expect_err("path traversal asset name must fail");
        assert_eq!(err2.code, crate::domain::DuskErrorCode::InvalidInput);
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
            download_url: format!("http://{addr}/files/dev/test.apk"),
            parts: Vec::new(),
        };
        let err = download_update(
            dir.path(),
            &bad_asset,
            "0.2.0",
            CancellationToken::new(),
            None,
            false,
            Some(&format!("http://{addr}")),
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
            Some(&format!("http://{addr}")),
        )
        .await
        .expect("valid sha must succeed");
        assert_eq!(std::fs::read(path).unwrap(), payload);
    }

    #[tokio::test]
    async fn download_reassembles_multipart_asset_and_verifies_sha256() {
        use sha2::{Digest, Sha256};

        let p0 = b"first-part-of-dusk-apk-";
        let p1 = b"second-part-of-dusk-apk!";
        let mut full = Vec::new();
        full.extend_from_slice(p0);
        full.extend_from_slice(p1);
        let full_sha = hex::encode(Sha256::digest(&full));
        let p0_sha = hex::encode(Sha256::digest(p0));
        let p1_sha = hex::encode(Sha256::digest(p1));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for body in [p0.as_slice(), p1.as_slice()] {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 512];
                let _ = sock.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.write_all(body).await;
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let multipart_asset = UpdateAsset {
            platform: "android".to_owned(),
            arch: "arm64".to_owned(),
            name: "DuskTavern-v0.2.1-android-arm64.apk".to_owned(),
            size: full.len() as u64,
            sha256: full_sha,
            download_url: String::new(),
            parts: vec![
                UpdateAssetPart {
                    index: 1,
                    name: "DuskTavern-v0.2.1-android-arm64.apk.part01".to_owned(),
                    size: p1.len() as u64,
                    sha256: p1_sha,
                    download_url: format!("http://{addr}/files/stable/part01"),
                },
                UpdateAssetPart {
                    index: 0,
                    name: "DuskTavern-v0.2.1-android-arm64.apk.part00".to_owned(),
                    size: p0.len() as u64,
                    sha256: p0_sha,
                    download_url: format!("http://{addr}/files/stable/part00"),
                },
            ],
        };

        let out_path = download_update(
            dir.path(),
            &multipart_asset,
            "0.2.1",
            CancellationToken::new(),
            None,
            false,
            Some(&format!("http://{addr}")),
        )
        .await
        .expect("multipart download must reassemble and pass sha256");
        assert_eq!(std::fs::read(out_path).unwrap(), full);
    }
}
