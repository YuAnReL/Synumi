use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    mem::size_of,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    slice,
};
use uuid::Uuid;
use windows_sys::{
    core::PCWSTR,
    Win32::{Foundation::LocalFree, Security::Cryptography::*},
};

const MAX_VAULT: u64 = 1024 * 1024;
const STORAGE: &str = "Could not read or save encrypted Windows credentials.";

pub type Result<T> = std::result::Result<T, &'static str>;

pub fn read_file(path: &Path, limit: u64) -> io::Result<Option<Vec<u8>>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::other("File exceeds the limit"));
    }
    Ok(Some(bytes))
}

pub struct Vault<T> {
    path: PathBuf,
    original: Option<Vec<u8>>,
    pub data: T,
}

impl<T: Default + DeserializeOwned + Serialize> Vault<T> {
    pub fn load(path: PathBuf, legacy: &Path) -> Result<Self> {
        let original = read_file(&path, MAX_VAULT).map_err(|_| STORAGE)?;
        let data = match original.as_deref() {
            Some(bytes) => serde_json::from_slice(&decrypt(bytes, legacy)?).map_err(|_| STORAGE)?,
            None => T::default(),
        };
        Ok(Self {
            path,
            original,
            data,
        })
    }

    pub fn save(&mut self) -> Result<()> {
        let plain = serde_json::to_vec(&self.data).map_err(|_| STORAGE)?;
        if plain.len() as u64 > MAX_VAULT - 4096 {
            return Err(STORAGE);
        }
        let encrypted = dpapi(&plain, true)?;
        if encrypted.len() as u64 > MAX_VAULT {
            return Err(STORAGE);
        }
        let temp = self.path.with_extension(format!("{}.tmp", Uuid::new_v4()));
        let result = (|| -> io::Result<()> {
            let mut output = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&temp)?;
            output.write_all(&encrypted)?;
            output.sync_all()?;
            drop(output);
            if read_file(&self.path, MAX_VAULT)? != self.original {
                return Err(io::Error::other("Credentials changed"));
            }
            fs::rename(&temp, &self.path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
            return Err(STORAGE);
        }
        self.original = Some(encrypted);
        Ok(())
    }
}

fn dpapi(bytes: &[u8], protect: bool) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // The returned memory is allocated by Windows and released with LocalFree.
    unsafe {
        let success = if protect {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if success == 0 {
            return Err(STORAGE);
        }
        if output.pbData.is_null() {
            return Err(STORAGE);
        }
        let data = slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(data)
    }
}

fn decrypt(bytes: &[u8], legacy: &Path) -> Result<Vec<u8>> {
    if !bytes.starts_with(b"v10") {
        return dpapi(bytes, false);
    }
    if bytes.len() < 31 {
        return Err(STORAGE);
    }
    let state = read_file(&legacy.join("Local State"), 2 * MAX_VAULT)
        .map_err(|_| STORAGE)?
        .ok_or(STORAGE)?;
    let state: Value = serde_json::from_slice(&state).map_err(|_| STORAGE)?;
    let encrypted = STANDARD
        .decode(state["os_crypt"]["encrypted_key"].as_str().ok_or(STORAGE)?)
        .map_err(|_| STORAGE)?;
    let mut key = dpapi(encrypted.strip_prefix(b"DPAPI").ok_or(STORAGE)?, false)?;
    let end = bytes.len() - 16;
    let result = aes_gcm(
        &key,
        bytes[3..15].try_into().unwrap(),
        &bytes[15..end],
        bytes[end..].try_into().unwrap(),
        false,
    );
    key.fill(0);
    result.map(|(plain, _)| plain)
}

struct Algorithm(BCRYPT_ALG_HANDLE);

impl Algorithm {
    fn open(name: PCWSTR) -> Result<Self> {
        let mut raw = null_mut();
        if unsafe { BCryptOpenAlgorithmProvider(&mut raw, name, null(), 0) } < 0 {
            return Err(STORAGE);
        }
        Ok(Self(raw))
    }
}

impl Drop for Algorithm {
    fn drop(&mut self) {
        unsafe {
            BCryptCloseAlgorithmProvider(self.0, 0);
        }
    }
}

struct Key(BCRYPT_KEY_HANDLE);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            BCryptDestroyKey(self.0);
        }
    }
}

fn aes_gcm(
    key: &[u8],
    mut nonce: [u8; 12],
    data: &[u8],
    mut tag: [u8; 16],
    encrypt: bool,
) -> Result<(Vec<u8>, [u8; 16])> {
    if key.len() != 32 || data.len() as u64 > MAX_VAULT {
        return Err(STORAGE);
    }
    let algorithm = Algorithm::open(BCRYPT_AES_ALGORITHM)?;
    let mode: Vec<u16> = "ChainingModeGCM".encode_utf16().chain([0]).collect();
    let mut raw_key = null_mut();
    // The CNG provider owns the key object when no object buffer is provided.
    unsafe {
        if BCryptSetProperty(
            algorithm.0,
            BCRYPT_CHAINING_MODE,
            mode.as_ptr().cast(),
            (mode.len() * 2) as u32,
            0,
        ) < 0
            || BCryptGenerateSymmetricKey(
                algorithm.0,
                &mut raw_key,
                null_mut(),
                0,
                key.as_ptr(),
                key.len() as u32,
                0,
            ) < 0
        {
            return Err(STORAGE);
        }
    }
    let key = Key(raw_key);
    let info = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
        cbSize: size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
        dwInfoVersion: 1,
        pbNonce: nonce.as_mut_ptr(),
        cbNonce: nonce.len() as u32,
        pbTag: tag.as_mut_ptr(),
        cbTag: tag.len() as u32,
        ..Default::default()
    };
    let mut output = vec![0; data.len()];
    let mut written = 0;
    let operation = if encrypt {
        BCryptEncrypt
    } else {
        BCryptDecrypt
    };
    let status = unsafe {
        operation(
            key.0,
            data.as_ptr(),
            data.len() as u32,
            (&info as *const BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO).cast(),
            null_mut(),
            0,
            output.as_mut_ptr(),
            output.len() as u32,
            &mut written,
            0,
        )
    };
    if status < 0 || written as usize != data.len() {
        return Err(STORAGE);
    }
    Ok((output, tag))
}

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    if unsafe {
        BCryptGenRandom(
            null_mut(),
            bytes.as_mut_ptr(),
            N as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    } < 0
    {
        return Err("Could not start secure ChatGPT authorization.");
    }
    Ok(bytes)
}

pub fn verify_rs256(modulus: &[u8], exponent: &[u8], input: &[u8], signature: &[u8]) -> bool {
    if !(128..=1024).contains(&modulus.len())
        || modulus[0] == 0
        || !(1..=8).contains(&exponent.len())
        || signature.len() != modulus.len()
    {
        return false;
    }
    let Ok(algorithm) = Algorithm::open(BCRYPT_RSA_ALGORITHM) else {
        return false;
    };
    // BCRYPT_RSAKEY_BLOB header, then big-endian public exponent and modulus.
    let mut blob = Vec::new();
    for field in [
        BCRYPT_RSAPUBLIC_MAGIC,
        (modulus.len() * 8) as u32,
        exponent.len() as u32,
        modulus.len() as u32,
        0,
        0,
    ] {
        blob.extend(field.to_le_bytes());
    }
    blob.extend(exponent);
    blob.extend(modulus);
    let mut raw_key = null_mut();
    if unsafe {
        BCryptImportKeyPair(
            algorithm.0,
            null_mut(),
            BCRYPT_RSAPUBLIC_BLOB,
            &mut raw_key,
            blob.as_ptr(),
            blob.len() as u32,
            0,
        )
    } < 0
    {
        return false;
    }
    let key = Key(raw_key);
    let hash = Sha256::digest(input);
    let padding = BCRYPT_PKCS1_PADDING_INFO {
        pszAlgId: BCRYPT_SHA256_ALGORITHM,
    };
    unsafe {
        BCryptVerifySignature(
            key.0,
            (&padding as *const BCRYPT_PKCS1_PADDING_INFO).cast(),
            hash.as_ptr(),
            hash.len() as u32,
            signature.as_ptr(),
            signature.len() as u32,
            BCRYPT_PAD_PKCS1,
        ) >= 0
    }
}

#[cfg(test)]
pub fn sign_rs256_for_test(input: &[u8]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let algorithm = Algorithm::open(BCRYPT_RSA_ALGORITHM).unwrap();
    let mut raw_key = null_mut();
    let mut blob = vec![0; 512];
    let mut signature = vec![0; 256];
    let mut size = 0;
    unsafe {
        assert!(BCryptGenerateKeyPair(algorithm.0, &mut raw_key, 2048, 0) >= 0);
        let key = Key(raw_key);
        assert!(BCryptFinalizeKeyPair(key.0, 0) >= 0);
        assert!(
            BCryptExportKey(
                key.0,
                null_mut(),
                BCRYPT_RSAPUBLIC_BLOB,
                blob.as_mut_ptr(),
                blob.len() as u32,
                &mut size,
                0
            ) >= 0
        );
        blob.truncate(size as usize);
        let padding = BCRYPT_PKCS1_PADDING_INFO {
            pszAlgId: BCRYPT_SHA256_ALGORITHM,
        };
        let hash = Sha256::digest(input);
        assert!(
            BCryptSignHash(
                key.0,
                (&padding as *const BCRYPT_PKCS1_PADDING_INFO).cast(),
                hash.as_ptr(),
                hash.len() as u32,
                signature.as_mut_ptr(),
                signature.len() as u32,
                &mut size,
                BCRYPT_PAD_PKCS1
            ) >= 0
        );
    }
    assert_eq!(size, 256);
    let exponent_end = 24 + u32::from_le_bytes(blob[8..12].try_into().unwrap()) as usize;
    (
        blob[exponent_end..].to_vec(),
        blob[24..exponent_end].to_vec(),
        signature,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn windows_dpapi_reads_and_writes_compatible_vaults() {
        let directory = std::env::temp_dir().join(format!("wr-vault-{}", Uuid::new_v4()));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("accounts.bin");
        let key = random::<32>().unwrap();
        let nonce = random::<12>().unwrap();
        let original = json!({"active":null,"profiles":[]});
        let (encrypted, tag) = aes_gcm(
            &key,
            nonce,
            &serde_json::to_vec(&original).unwrap(),
            [0; 16],
            true,
        )
        .unwrap();
        let state = json!({"os_crypt":{"encrypted_key": STANDARD.encode([b"DPAPI".as_slice(), &dpapi(&key, true).unwrap()].concat())}});
        fs::write(directory.join("Local State"), state.to_string()).unwrap();
        fs::write(
            &path,
            [b"v10".as_slice(), &nonce, &encrypted, &tag].concat(),
        )
        .unwrap();
        let mut vault = Vault::<Value>::load(path.clone(), &directory).unwrap();
        assert_eq!(vault.data, original);
        vault.data = json!({"active":"synthetic"});
        vault.save().unwrap();
        assert_eq!(
            Vault::<Value>::load(path.clone(), &directory).unwrap().data,
            vault.data
        );
        fs::write(&path, b"concurrent edit").unwrap();
        assert!(vault.save().is_err());
        assert_eq!(fs::read(&path).unwrap(), b"concurrent edit");
        fs::remove_file(path).unwrap();
        fs::remove_file(directory.join("Local State")).unwrap();
        fs::remove_dir(directory).unwrap();
    }
}
