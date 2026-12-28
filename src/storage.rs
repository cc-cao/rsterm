use crate::model::{AppData, KnownHostEntry};
use base64::Engine;
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory,
};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};

pub fn config_dir() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("rsterm")
}

pub fn data_file_path() -> PathBuf {
    config_dir().join("data.json")
}

pub fn load_app_data() -> AppData {
    let path = data_file_path();
    let Ok(text) = fs::read_to_string(&path) else {
        return AppData::default();
    };
    serde_json::from_str::<AppData>(&text).unwrap_or_default()
}

pub fn save_app_data(data: &AppData) -> Result<(), String> {
    let dir = config_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create config dir: {e}"))?;
    let path = data_file_path();
    let json = serde_json::to_string_pretty(data)
        .map_err(|e| format!("Failed to serialize app data: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json).map_err(|e| format!("Failed to write config temp file: {e}"))?;
    fs::rename(&tmp, &path).map_err(|e| format!("Failed to finalize config file: {e}"))?;
    Ok(())
}

/// Encrypts a UTF-8 password using Windows DPAPI (current user scope) and returns base64.
pub fn protect_password(plain: &str) -> Result<String, String> {
    if plain.is_empty() {
        return Ok(String::new());
    }
    let bytes = plain.as_bytes();
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).map_err(|_| "Password too long".to_string())?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &input,
            windows::core::PCWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .map_err(|e| format!("DPAPI encrypt failed: {e}"))?;
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let encoded = base64::engine::general_purpose::STANDARD.encode(slice);
        let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
        Ok(encoded)
    }
}

/// Decrypts a base64-encoded DPAPI password blob.
pub fn unprotect_password(encoded: &str) -> Result<String, String> {
    if encoded.is_empty() {
        return Ok(String::new());
    }
    let raw = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|e| format!("Invalid encrypted password base64: {e}"))?;
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(raw.len()).map_err(|_| "Blob too large".to_string())?,
        pbData: raw.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .map_err(|e| format!("DPAPI decrypt failed: {e}"))?;
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let plain = String::from_utf8(slice.to_vec())
            .map_err(|e| format!("Decrypted password is not UTF-8: {e}"))?;
        let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
        Ok(plain)
    }
}

pub enum KnownHostStatus {
    Matched,
    Unknown,
    Mismatch { old_fingerprint: String },
}

pub fn check_known_host(
    known_hosts: &[KnownHostEntry],
    host: &str,
    port: u16,
    fingerprint: &str,
) -> KnownHostStatus {
    match known_hosts
        .iter()
        .find(|entry| entry.host.eq_ignore_ascii_case(host) && entry.port == port)
    {
        None => KnownHostStatus::Unknown,
        Some(entry) if entry.fingerprint == fingerprint => KnownHostStatus::Matched,
        Some(entry) => KnownHostStatus::Mismatch {
            old_fingerprint: entry.fingerprint.clone(),
        },
    }
}

pub fn upsert_known_host(
    known_hosts: &mut Vec<KnownHostEntry>,
    host: String,
    port: u16,
    algorithm: String,
    fingerprint: String,
) {
    if let Some(existing) = known_hosts
        .iter_mut()
        .find(|entry| entry.host.eq_ignore_ascii_case(&host) && entry.port == port)
    {
        existing.algorithm = algorithm;
        existing.fingerprint = fingerprint;
    } else {
        known_hosts.push(KnownHostEntry {
            host,
            port,
            algorithm,
            fingerprint,
        });
    }
}

/// Enumerates installed system font families via DirectWrite, prioritizing popular monospace fonts.
pub fn enumerate_font_families() -> Vec<String> {
    let mut all = BTreeSet::new();
    unsafe {
        if let Ok(factory) =
            DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED)
        {
            let mut collection = None;
            if factory
                .GetSystemFontCollection(&mut collection, false)
                .is_ok()
                && let Some(collection) = collection
            {
                let count = collection.GetFontFamilyCount();
                for i in 0..count {
                    let Ok(family) = collection.GetFontFamily(i) else {
                        continue;
                    };
                    let Ok(names) = family.GetFamilyNames() else {
                        continue;
                    };
                    let mut idx = 0u32;
                    let mut exists = false.into();
                    let _ = names.FindLocaleName(windows::core::w!("en-us"), &mut idx, &mut exists);
                    let target_idx = if exists.as_bool() { idx } else { 0 };
                    let Ok(len) = names.GetStringLength(target_idx) else {
                        continue;
                    };
                    let mut buf = vec![0u16; (len + 1) as usize];
                    if names.GetString(target_idx, &mut buf).is_ok() {
                        let name = String::from_utf16_lossy(&buf[..len as usize]);
                        if !name.trim().is_empty() {
                            all.insert(name);
                        }
                    }
                }
            }
        }
    }

    let preferred = [
        "Cascadia Mono",
        "Cascadia Code",
        "JetBrains Mono",
        "Fira Code",
        "Consolas",
        "Sarasa Mono SC",
        "Maple Mono",
        "Hack",
        "Source Code Pro",
        "Menlo",
        "DejaVu Sans Mono",
        "Courier New",
    ];

    let mut result = Vec::with_capacity(all.len().max(preferred.len()));
    for p in preferred {
        if all.remove(p) {
            result.push(p.to_string());
        }
    }
    for name in all {
        result.push(name);
    }
    if result.is_empty() {
        result.push("Consolas".to_string());
        result.push("Cascadia Mono".to_string());
        result.push("Courier New".to_string());
    }
    result
}
