//! `--import-zro`: copy sign-ins (cookies) from production zro into this
//! profile, once. zro keeps them in WebView2's cookie database, each value
//! encrypted with AES-256-GCM under a key that Windows DPAPI protects for the
//! current user, as in Chromium. The cookies go through Servo's own cookie
//! rules (domain matching, `__Host-`/`__Secure-` prefixes) and are saved with
//! the rest of the profile, encrypted (see patches/README, servo-net).
//! Nothing here prints or logs a cookie value.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use cookie::{Cookie, SameSite};
use url::Url;

/// Imports zro's cookies into `servo`'s cookie store and prints a summary.
pub fn import_zro_cookies(servo: &servo::Servo) {
    match read_zro_cookies() {
        Ok((cookies, skipped)) => {
            let count = cookies.len();
            for (url, cookie) in cookies {
                servo
                    .site_data_manager()
                    .set_cookie_for_url(url, cookie, None);
            }
            let skipped: Vec<String> = skipped
                .iter()
                .map(|(reason, count)| format!("{count} {reason}"))
                .collect();
            if skipped.is_empty() {
                println!("Imported {count} cookies from zro");
            } else {
                println!("Imported {count} cookies from zro; skipped {}", skipped.join(", "));
            }
        },
        Err(error) => eprintln!("Could not import from zro: {error}"),
    }
}

type Skipped = BTreeMap<&'static str, usize>;

fn read_zro_cookies() -> Result<(Vec<(Url, Cookie<'static>)>, Skipped), String> {
    let data = zro_data_dir().ok_or("zro's data folder was not found")?;
    let key = cookie_key(&data.join("Local State"))?;
    let database = data.join("Default").join("Network").join("Cookies");
    if !database.exists() {
        return Err("zro has no cookie database yet".into());
    }
    // Read a copy: zro may hold the database open, and the copy is closed
    // and deleted when done. It only holds the encrypted values.
    let copy = std::env::temp_dir().join(format!("zro-import-{}.sqlite", std::process::id()));
    std::fs::copy(&database, &copy).map_err(|_| "close zro first: its cookie database is in use")?;
    let result = read_database(&copy, &key);
    let _ = std::fs::remove_file(&copy);
    result
}

/// `%LOCALAPPDATA%\com.zro.browser\EBWebView`, WebView2's data folder for zro.
/// For tests, ZRO_IMPORT_FROM names another folder laid out the same way.
fn zro_data_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("ZRO_IMPORT_FROM") {
        return Some(PathBuf::from(dir));
    }
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
        .join("com.zro.browser")
        .join("EBWebView");
    dir.is_dir().then_some(dir)
}

/// The AES key from `Local State`: base64 of "DPAPI" followed by the key
/// sealed with DPAPI for this Windows user.
fn cookie_key(local_state: &Path) -> Result<Vec<u8>, String> {
    let text = std::fs::read_to_string(local_state).map_err(|_| "zro's Local State is missing")?;
    let json: serde_json::Value = serde_json::from_str(&text).map_err(|_| "zro's Local State is not JSON")?;
    let encoded = json["os_crypt"]["encrypted_key"]
        .as_str()
        .ok_or("zro's Local State has no cookie key")?;
    let sealed = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| "zro's cookie key is not base64")?;
    let sealed = sealed
        .strip_prefix(b"DPAPI")
        .ok_or("zro's cookie key is in an unknown format")?;
    let key = dpapi_unprotect(sealed).ok_or("Windows could not unlock zro's cookie key")?;
    if key.len() != 32 {
        return Err("zro's cookie key has an unexpected length".into());
    }
    Ok(key)
}

fn read_database(path: &Path, key: &[u8]) -> Result<(Vec<(Url, Cookie<'static>)>, Skipped), String> {
    let connection = rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| "zro's cookie database could not be opened")?;
    // From schema version 24, Chromium puts SHA-256(host) before each value.
    let version: i64 = connection
        .query_row("SELECT value FROM meta WHERE key = 'version'", [], |row| {
            row.get::<_, String>(0)
        })
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| "bad cookie key")?;
    let mut statement = connection
        .prepare(
            "SELECT host_key, name, value, encrypted_value, path, expires_utc, is_secure, \
             is_httponly, has_expires, samesite, top_frame_site_key FROM cookies",
        )
        .map_err(|_| "zro's cookie database has an unknown layout")?;
    let mut rows = statement.query([]).map_err(|_| "zro's cookies could not be read")?;
    let mut cookies = Vec::new();
    let mut skipped = Skipped::new();
    let now = time::OffsetDateTime::now_utc();
    while let Ok(Some(row)) = rows.next() {
        let host: String = row.get(0).unwrap_or_default();
        let name: String = row.get(1).unwrap_or_default();
        let plain: String = row.get(2).unwrap_or_default();
        let sealed: Vec<u8> = row.get(3).unwrap_or_default();
        let path: String = row.get(4).unwrap_or_default();
        let expires_utc: i64 = row.get(5).unwrap_or(0);
        let secure: bool = row.get(6).unwrap_or(false);
        let http_only: bool = row.get(7).unwrap_or(false);
        let has_expires: bool = row.get(8).unwrap_or(false);
        let same_site: i64 = row.get(9).unwrap_or(-1);
        let partition: String = row.get(10).unwrap_or_default();
        if !partition.is_empty() {
            // Partitioned (CHIPS) cookies belong to one embedding site, which
            // Servo's cookie store does not model.
            *skipped.entry("partitioned").or_default() += 1;
            continue;
        }
        let value = if sealed.is_empty() {
            Some(plain)
        } else {
            decrypt(&cipher, &sealed, version, &mut skipped)
        };
        let Some(value) = value else { continue };
        // Chromium time: microseconds since 1601-01-01 UTC.
        let expires = (has_expires && expires_utc > 0)
            .then(|| {
                time::OffsetDateTime::from_unix_timestamp(expires_utc / 1_000_000 - 11_644_473_600).ok()
            })
            .flatten();
        if expires.is_some_and(|expires| expires <= now) {
            *skipped.entry("expired").or_default() += 1;
            continue;
        }
        let domain = host.strip_prefix('.');
        let Ok(url) = Url::parse(&format!("https://{}{}", domain.unwrap_or(&host), path)) else {
            *skipped.entry("unusable").or_default() += 1;
            continue;
        };
        let mut cookie = Cookie::build((name, value))
            .path(path)
            .secure(secure)
            .http_only(http_only);
        if let Some(domain) = domain {
            cookie = cookie.domain(domain.to_owned());
        }
        if let Some(expires) = expires {
            cookie = cookie.expires(expires);
        }
        cookie = match same_site {
            0 => cookie.same_site(SameSite::None),
            1 => cookie.same_site(SameSite::Lax),
            2 => cookie.same_site(SameSite::Strict),
            _ => cookie,
        };
        cookies.push((url, cookie.build().into_owned()));
    }
    Ok((cookies, skipped))
}

/// "v10"/"v11" + 12-byte nonce + AES-256-GCM ciphertext and tag. "v20"
/// values are bound to the browser that wrote them and cannot be read here.
fn decrypt(cipher: &Aes256Gcm, sealed: &[u8], version: i64, skipped: &mut Skipped) -> Option<String> {
    let body = match sealed.get(..3) {
        Some(b"v10" | b"v11") => &sealed[3..],
        Some(b"v20") => {
            *skipped.entry("bound to zro").or_default() += 1;
            return None;
        },
        _ => {
            *skipped.entry("unknown format").or_default() += 1;
            return None;
        },
    };
    let (Some(nonce), Some(ciphertext)) = (body.get(..12), body.get(12..)) else {
        *skipped.entry("unknown format").or_default() += 1;
        return None;
    };
    let Ok(nonce) = <&Nonce<_>>::try_from(nonce) else {
        *skipped.entry("unknown format").or_default() += 1;
        return None;
    };
    let Ok(clear) = cipher.decrypt(nonce, ciphertext) else {
        *skipped.entry("undecryptable").or_default() += 1;
        return None;
    };
    let clear = if version >= 24 { clear.get(32..)?.to_vec() } else { clear };
    match String::from_utf8(clear) {
        Ok(value) => Some(value),
        Err(_) => {
            *skipped.entry("not text").or_default() += 1;
            None
        },
    }
}

fn dpapi_unprotect(data: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len()).ok()?,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // SAFETY: `input` points at `data` for the call; on success `output` is a
    // LocalAlloc'd buffer that is copied and then freed.
    unsafe {
        let ok = CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        );
        if ok == 0 || output.pbData.is_null() {
            return None;
        }
        let key = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData as _);
        Some(key)
    }
}
