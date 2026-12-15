use base64::{Engine, engine::general_purpose::STANDARD};
use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};
use semver::Version;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};

const ROOT: &str = "https://github.com/zuucha-gg/ytm-desk-next/releases/download/";
const LIMIT: u64 = 150 * 1024 * 1024;

pub fn newer(candidate: &str, current: &str) -> bool {
    match (Version::parse(candidate), Version::parse(current)) {
        (Ok(a), Ok(b)) => a.cmp_precedence(&b).is_gt(),
        _ => false,
    }
}

pub fn installer_version(url: &str) -> Option<&str> {
    let (tag, name) = url.strip_prefix(ROOT)?.split_once('/')?;
    let version = tag.strip_prefix(['v', 'V']).unwrap_or(tag);
    Version::parse(version).ok()?;
    let name = name.replace("%20", " ").to_ascii_lowercase();
    (name.len() < 200
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || b" ._-+".contains(&c))
        && name.starts_with("ytm")
        && name.contains("setup")
        && name.contains("x64")
        && name.ends_with(".exe")).then_some(version)
}

pub fn signed_asset<'a>(assets: &'a [serde_json::Value], version: &str) -> Option<&'a str> {
    let urls = || assets.iter().filter_map(|item| item["browser_download_url"].as_str());
    urls().find(|url| installer_version(url) == Some(version)
        && urls().any(|sig| sig.strip_suffix(".sig") == Some(*url)))
}

fn verify(key: &[u8], version: &str, hash: &str, signature: &[u8]) -> bool {
    let message = format!("YTM Desk Next\n{version}\n{hash}\n");
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, key)
        .verify(message.as_bytes(), signature).is_ok()
}

pub fn verified_copy(
    mut input: impl Read, mut output: impl Write, version: &str, signature: &[u8],
) -> Result<String, String> {
    let key = STANDARD.decode(include_str!("../update-public-key.txt").trim())
        .map_err(|_| "更新验证公钥无效")?;
    let mut digest = Sha256::new();
    let mut bytes = 0u64;
    let mut buf = [0u8; 64 * 1024];
    let mut magic = [0; 2];
    input.read_exact(&mut magic).map_err(|_| "安装包不完整")?;
    if magic != *b"MZ" { return Err("安装包格式错误".into()); }
    let mut stream = magic.as_slice().chain(input);
    loop {
        let n = stream.read(&mut buf).map_err(|_| "下载更新包中断")?;
        if n == 0 { break; }
        bytes += n as u64;
        if bytes > LIMIT { return Err("安装包超过大小限制".into()); }
        digest.update(&buf[..n]);
        output.write_all(&buf[..n]).map_err(|_| "保存更新包失败")?;
    }
    output.flush().map_err(|_| "保存更新包失败")?;
    let hash = format!("{:x}", digest.finalize());
    if bytes < 65_536 || !verify(&key, version, &hash, signature) {
        return Err("安装包签名验证失败，已取消更新".into());
    }
    Ok(hash)
}

#[cfg(test)]
mod tests {
    use super::*;
    const URL: &str = "https://github.com/zuucha-gg/ytm-desk-next/releases/download/v1.1.6/YTM%20Desk%20Next_1.1.6_x64-setup.exe";
    #[test]
    fn only_signed_matching_release() {
        let assets = serde_json::json!([{"browser_download_url":URL},{"browser_download_url":format!("{URL}.sig")}]);
        let list = assets.as_array().unwrap();
        assert_eq!(signed_asset(list, "1.1.6"), Some(URL));
        assert!(signed_asset(&list[..1], "1.1.6").is_none());
        assert!(signed_asset(list, "1.1.7").is_none());
        for bad in [URL.replace("github.com", "github.com.example"), URL.replace("setup", "../setup"),
            URL.replace("setup", "%2fsetup"), format!("{URL}?redirect=1"), URL.replace("x64", "arm64")] {
            assert!(installer_version(&bad).is_none());
        }
        assert!(!newer("1.1.5-preview.1", "1.1.5"));
        assert!(!newer("1.1.5+2", "1.1.5"));
        assert!(newer("1.1.6-beta.1", "1.1.5"));
    }
    #[test]
    fn signature_binds_version_and_contents() {
        use ring::{rand::SystemRandom, signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair}};
        let rng = SystemRandom::new();
        let alg = &ECDSA_P256_SHA256_FIXED_SIGNING;
        let doc = EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
        let pair = EcdsaKeyPair::from_pkcs8(alg, doc.as_ref(), &rng).unwrap();
        let sig = pair.sign(&rng, b"YTM Desk Next\n1.1.6\nabc\n").unwrap();
        let public = pair.public_key().as_ref();
        assert!(verify(public, "1.1.6", "abc", sig.as_ref()));
        assert!(!verify(public, "1.1.7", "abc", sig.as_ref()));
        assert!(!verify(public, "1.1.6", "def", sig.as_ref()));
        assert!(verified_copy(&b"MZ"[..], Vec::new(), "1.1.6", sig.as_ref()).is_err());
    }
    #[test]
    fn check_local_package_when_supplied() {
        let Some(path) = std::env::var_os("YTM_VERIFY_PACKAGE") else {return;};
        let sig = std::fs::read(format!("{}.sig", path.to_string_lossy())).unwrap();
        verified_copy(std::fs::File::open(path).unwrap(), std::io::sink(), env!("CARGO_PKG_VERSION"), &sig).unwrap();
    }
}
