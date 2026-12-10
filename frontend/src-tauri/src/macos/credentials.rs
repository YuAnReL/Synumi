use crate::platform_input::system;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{de::DeserializeOwned, Serialize};
use sha2::{Digest, Sha256};
use std::{
    ffi::CString,
    fs,
    io::{self, Read},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::Mutex,
};

const MAX_VAULT: usize = 1024 * 1024;
const STORAGE: &str = "Could not read or save credentials in the macOS Keychain.";
static VAULT_LOCK: Mutex<()> = Mutex::new(());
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
    account: CString,
    original: Option<Vec<u8>>,
    pub data: T,
}

impl<T: Default + DeserializeOwned + Serialize> Vault<T> {
    pub fn load(path: PathBuf, _: &Path) -> Result<Self> {
        // Isolated configurations cannot see the default profile's credentials.
        let parent = path
            .parent()
            .ok_or(STORAGE)?
            .canonicalize()
            .map_err(|_| STORAGE)?;
        let name = path.file_name().ok_or(STORAGE)?;
        let profile = URL_SAFE_NO_PAD.encode(Sha256::digest(parent.as_os_str().as_bytes()));
        let account =
            CString::new(format!("{}:{profile}", name.to_string_lossy())).map_err(|_| STORAGE)?;
        let original = read_secret(&account)?;
        let data = original
            .as_deref()
            .map(serde_json::from_slice)
            .transpose()
            .map_err(|_| STORAGE)?
            .unwrap_or_default();
        Ok(Self {
            account,
            original,
            data,
        })
    }

    pub fn save(&mut self) -> Result<()> {
        let plain = serde_json::to_vec(&self.data).map_err(|_| STORAGE)?;
        if plain.len() > MAX_VAULT {
            return Err(STORAGE);
        }
        let _locked = VAULT_LOCK.lock().map_err(|_| STORAGE)?;
        if read_secret(&self.account)? != self.original {
            return Err(STORAGE);
        }
        write_secret(&self.account, &plain, self.original.is_some())?;
        self.original = Some(plain);
        Ok(())
    }
}

#[cfg(not(test))]
fn read_secret(account: &CString) -> Result<Option<Vec<u8>>> {
    system::secret_read(account, MAX_VAULT).map_err(|_| STORAGE)
}

#[cfg(not(test))]
fn write_secret(account: &CString, plain: &[u8], existing: bool) -> Result<()> {
    system::secret_write(account, plain, existing)
        .then_some(())
        .ok_or(STORAGE)
}

#[cfg(test)]
type TestVault = std::collections::HashMap<CString, Vec<u8>>;
#[cfg(test)]
static TEST_VAULT: std::sync::LazyLock<Mutex<TestVault>> =
    std::sync::LazyLock::new(|| Mutex::new(TestVault::new()));

#[cfg(test)]
fn read_secret(account: &CString) -> Result<Option<Vec<u8>>> {
    Ok(TEST_VAULT
        .lock()
        .map_err(|_| STORAGE)?
        .get(account)
        .cloned())
}

#[cfg(test)]
fn write_secret(account: &CString, plain: &[u8], _: bool) -> Result<()> {
    TEST_VAULT
        .lock()
        .map_err(|_| STORAGE)?
        .insert(account.clone(), plain.to_vec());
    Ok(())
}

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    system::random(&mut bytes)
        .then_some(bytes)
        .ok_or("Could not generate secure authorization randomness.")
}

fn der(tag: u8, content: &[u8], output: &mut Vec<u8>) {
    output.push(tag);
    let length = content.len();
    if length < 128 {
        output.push(length as u8);
    } else {
        let encoded = length.to_be_bytes();
        let start = encoded.iter().position(|&byte| byte != 0).unwrap();
        output.push(0x80 | (encoded.len() - start) as u8);
        output.extend_from_slice(&encoded[start..]);
    }
    output.extend_from_slice(content);
}

fn integer(bytes: &[u8], output: &mut Vec<u8>) {
    if bytes[0] & 0x80 == 0 {
        der(2, bytes, output);
    } else {
        der(2, &[&[0], bytes].concat(), output);
    }
}

pub fn verify_rs256(modulus: &[u8], exponent: &[u8], input: &[u8], signature: &[u8]) -> bool {
    if !(256..=512).contains(&modulus.len())
        || !(1..=8).contains(&exponent.len())
        || modulus[0] == 0
        || exponent[0] == 0
        || signature.len() != modulus.len()
    {
        return false;
    }
    let mut parameters = Vec::new();
    integer(modulus, &mut parameters);
    integer(exponent, &mut parameters);
    let mut key = Vec::new();
    der(0x30, &parameters, &mut key);
    system::verify_rs256(&key, input, signature)
}

#[cfg(test)]
pub fn sign_rs256_for_test(input: &[u8]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    fn element<'a>(input: &mut &'a [u8], tag: u8) -> &'a [u8] {
        assert_eq!(input[0], tag);
        let mut length = usize::from(input[1]);
        *input = &input[2..];
        if length >= 128 {
            let width = length & 0x7f;
            length = input[..width]
                .iter()
                .fold(0, |n, byte| n * 256 + usize::from(*byte));
            *input = &input[width..];
        }
        let (body, rest) = input.split_at(length);
        *input = rest;
        body
    }
    let (key, signature) = system::test_sign_rs256(input).expect("test key and signature");
    let mut key = element(&mut key.as_slice(), 0x30);
    let modulus = element(&mut key, 2);
    let exponent = element(&mut key, 2);
    (
        modulus.strip_prefix(&[0]).unwrap_or(modulus).to_vec(),
        exponent.to_vec(),
        signature,
    )
}
