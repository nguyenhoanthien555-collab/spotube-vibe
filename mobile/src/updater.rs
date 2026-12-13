use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const ALLOWED_HTTPS_HOSTS: &[&str] = &[
    "raw.githubusercontent.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct UpdateManifest {
    pub version: String,
    #[serde(alias = "versionCode")]
    pub version_code: u32,
    pub changelog: String,
    #[serde(alias = "apkUrl")]
    pub apk_url: String,
    #[serde(alias = "iosUrl")]
    pub ios_url: String,
    pub sha256: String,
    pub repo: String,
    pub branch: String,
}

pub fn parse_semver(version: &str) -> (u32, u32, u32) {
    let trimmed = version.trim().trim_start_matches(['v', 'V']);
    let mut parts = [0u32; 3];
    for (idx, part) in trimmed.split('.').take(3).enumerate() {
        let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
        parts[idx] = digits.parse().unwrap_or(0);
    }
    (parts[0], parts[1], parts[2])
}

pub fn is_newer_version(remote: &str, local: &str) -> bool {
    parse_semver(remote) > parse_semver(local)
}

pub fn is_allowed_update_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let rest = if let Some(https_rest) = trimmed.strip_prefix("https://") {
        https_rest
    } else if cfg!(test)
        && let Some(local_rest) = trimmed.strip_prefix("http://127.0.0.1:")
    {
        return !local_rest.is_empty() && !local_rest.contains('@');
    } else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host = authority.split(':').next().unwrap_or("");
    ALLOWED_HTTPS_HOSTS
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
}

pub fn sha256_digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub fn verify_sha256_hex(bytes: &[u8], expected_hex: &str) -> bool {
    let expected = expected_hex.trim();
    if expected.is_empty() {
        return true;
    }
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    let digest = Sha256::digest(bytes);
    let actual: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    actual.eq_ignore_ascii_case(expected)
}

pub struct Sha256Hasher(Sha256);

impl Sha256Hasher {
    pub fn new() -> Self {
        Self(Sha256::new())
    }

    pub fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }

    pub fn matches_hex(self, expected_hex: &str) -> bool {
        let expected = expected_hex.trim();
        if expected.is_empty() {
            return true;
        }
        if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
            return false;
        }
        let actual: String = self.0.finalize().iter().map(|b| format!("{b:02x}")).collect();
        actual.eq_ignore_ascii_case(expected)
    }
}

impl Default for Sha256Hasher {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_v_prefix_and_prerelease_suffix() {
        assert_eq!(parse_semver("v1.7.0"), (1, 7, 0));
        assert_eq!(parse_semver("0.2.0-beta1"), (0, 2, 0));
        assert!(is_newer_version("0.2.0", "0.1.0"));
        assert!(is_newer_version("v1.0.0", "0.9.9"));
        assert!(!is_newer_version("0.1.0", "0.1.0"));
        assert!(!is_newer_version("0.0.9", "0.1.0"));
    }

    #[test]
    fn enforces_strict_https_github_allowlist() {
        assert!(is_allowed_update_url(
            "https://github.com/nguyenhoanthien555-collab/Spotube_released/releases/download/v0.2.0/Sora-Android.apk"
        ));
        assert!(is_allowed_update_url(
            "https://objects.githubusercontent.com/github-production-release-asset/foo.apk"
        ));
        assert!(is_allowed_update_url(
            "https://raw.githubusercontent.com/nguyenhoanthien555-collab/Spotube_released/main/mobile_version.json"
        ));
        assert!(!is_allowed_update_url("http://github.com/evil.apk"));
        assert!(!is_allowed_update_url("https://evil.example.com/Sora.apk"));
        assert!(!is_allowed_update_url("https://user@github.com/Sora.apk"));
        assert!(!is_allowed_update_url("https://github.com.evil.org/Sora.apk"));
    }

    #[test]
    fn parses_manifest_and_verifies_sha256() {
        let json = r#"{
            "version": "0.2.0",
            "versionCode": 2,
            "changelog": "Standalone YTM + Audio Pro",
            "apkUrl": "https://github.com/nguyenhoanthien555-collab/Spotube_released/releases/download/v0.2.0/Sora.apk",
            "iosUrl": "https://github.com/nguyenhoanthien555-collab/Spotube_released/releases/tag/v0.2.0",
            "sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        }"#;
        let manifest: UpdateManifest = serde_json::from_str(json).unwrap();
        assert_eq!(manifest.version, "0.2.0");
        assert_eq!(manifest.version_code, 2);
        assert!(is_allowed_update_url(&manifest.apk_url));
        assert!(verify_sha256_hex(b"", &manifest.sha256));
        assert!(!verify_sha256_hex(b"tampered", &manifest.sha256));
        assert!(verify_sha256_hex(b"anything", ""));
    }
}
