//! Building and signing packages. Used only on the developer's computer.

use crate::{Hex, MAGIC, Manifest, Reject, Role, SIGNATURE, head_len, read, sha256};
use ed25519_dalek::Signer;
pub use ed25519_dalek::SigningKey;
use pkcs8::{DecodePrivateKey, EncodePrivateKey, LineEnding};
use std::fmt::Write;

/// Details of the package to build.
#[derive(Clone, Debug)]
pub struct Info {
    pub model: String,
    pub board: String,
    pub sale: bool,
    pub version: String,
    pub counter: u32,
}

/// An unsigned package. The signature is left empty, no machine accepts it.
pub fn build(i: &Info, parts: &[(Role, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let word = |s: &str| !s.is_empty() && s.len() <= 24 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if let Some(bad) = [&i.model, &i.board, &i.version].into_iter().find(|s| !word(s)) {
        return Err(format!("\"{bad}\": only letters, digits, dot and dash, at most 24 characters"));
    }
    let mut m = format!("model {}\nboard {}\nkind {}\nversion {}\ncounter {}\n", i.model, i.board, if i.sale { "sale" } else { "test" }, i.version, i.counter);
    for (role, b) in parts {
        let _ = writeln!(m, "part {} {} {}", role.name(), b.len(), Hex(&sha256(b)));
    }
    let mut out = MAGIC.to_vec();
    out.extend(u32::try_from(m.len()).unwrap_or(u32::MAX).to_le_bytes());
    out.extend(m.as_bytes());
    out.extend([0; SIGNATURE]);
    parts.iter().for_each(|(_, b)| out.extend(b));
    read(&out).map_err(|_| "the package could not be built: the same card may be given twice".to_string())?;
    Ok(out)
}

/// Signs the package in place. Checks first that the parts are intact, so that a download error is never signed.
pub fn sign(package: &mut [u8], key: &SigningKey) -> Result<Manifest, Reject> {
    let m = read(package)?;
    if m.parts.iter().any(|p| package.get(p.at..p.at + p.len as usize).is_none_or(|b| sha256(b) != p.sha256)) {
        return Err(Reject::Damaged);
    }
    let head = head_len(package)?.ok_or(Reject::NotPackage)?;
    let sig = key.sign(&package[..head - SIGNATURE]);
    package[head - SIGNATURE..head].copy_from_slice(&sig.to_bytes());
    Ok(m)
}

pub fn new_key() -> SigningKey {
    let mut b = [0; 32];
    getrandom::fill(&mut b).expect("no random number generator");
    SigningKey::from_bytes(&b)
}

/// The secret key encrypted with a password (PKCS#8 PEM).
pub fn lock(key: &SigningKey, password: &str) -> Result<String, String> {
    key.to_pkcs8_encrypted_pem(password, LineEnding::LF).map(|p| p.to_string()).map_err(|e| e.to_string())
}

pub fn unlock(pem: &str, password: &str) -> Result<SigningKey, String> {
    SigningKey::from_pkcs8_encrypted_pem(pem, password).map_err(|_| "the key could not be opened: wrong password or damaged file".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Identity, Keys, Part, open};

    fn info() -> Info {
        Info { model: "sts17".into(), board: "r1".into(), sale: false, version: "1.4.0".into(), counter: 3 }
    }
    fn me() -> Identity {
        Identity { model: "sts17".into(), board: "r1".into(), sale: false, counter: 3 }
    }
    fn keys(r: &SigningKey, b: &SigningKey, t: &SigningKey) -> Keys {
        Keys { release: Some(r.verifying_key()), backup: Some(b.verifying_key()), test: Some(t.verifying_key()) }
    }
    fn package(i: &Info, key: &SigningKey) -> Vec<u8> {
        let mut p = build(i, &[(Role::Main, vec![1; 1000]), (Role::Net, vec![2; 500])]).unwrap();
        sign(&mut p, key).unwrap();
        p
    }

    #[test]
    fn only_the_right_machine_accepts_a_signed_package() {
        let (r, b, t) = (new_key(), new_key(), new_key());
        let k = keys(&r, &b, &t);
        let p = package(&info(), &r);
        let m = open(&p[..crate::HEAD_MAX.min(p.len())], &k, &me()).unwrap();
        let net: &Part = m.part(Role::Net).unwrap();
        assert_eq!((m.version.as_str(), &p[net.at..], m.part(Role::Head)), ("1.4.0", &[2; 500][..], None));

        let no = |i: Info, id: Identity, why| assert_eq!(open(&package(&i, &r), &k, &id), Err(why));
        no(Info { model: "sts25".into(), ..info() }, me(), Reject::Model);
        no(Info { board: "r2".into(), ..info() }, me(), Reject::Board);
        no(Info { sale: true, ..info() }, me(), Reject::Kind);
        no(info(), Identity { sale: true, ..me() }, Reject::Kind);
        no(Info { counter: 2, ..info() }, me(), Reject::Old);
        assert!(open(&package(&Info { counter: 9, ..info() }, &r), &k, &me()).is_ok());
    }

    #[test]
    fn tampering_and_wrong_keys_are_caught() {
        let (r, b, t) = (new_key(), new_key(), new_key());
        let k = keys(&r, &b, &t);
        let good = package(&info(), &r);
        for i in 0..head_len(&good).unwrap().unwrap() {
            let mut p = good.clone();
            p[i] ^= 1;
            assert!(open(&p, &k, &me()).is_err(), "{i}. byte");
        }
        assert_eq!(open(&build(&info(), &[]).unwrap(), &k, &me()), Err(Reject::Signature), "unsigned");
        assert_eq!(open(&package(&info(), &new_key()), &k, &me()), Err(Reject::Signature));
        assert_eq!(open(&good, &Keys::default(), &me()), Err(Reject::Signature), "nothing is installed while there is no key");
        // The test key works only on a test machine
        assert!(open(&package(&info(), &t), &k, &me()).is_ok());
        assert!(open(&package(&info(), &b), &k, &me()).is_ok(), "if the release key is lost, the backup takes its place");
        assert_eq!(open(&package(&Info { sale: true, ..info() }, &t), &k, &Identity { sale: true, ..me() }), Err(Reject::Signature));
        // A damaged part is not signed
        let mut p = good;
        *p.last_mut().unwrap() ^= 1;
        assert_eq!(sign(&mut p, &r), Err(Reject::Damaged));
    }

    #[test]
    fn key_file_opens_only_with_its_password() {
        let k = new_key();
        let pem = lock(&k, "password").unwrap();
        assert!(pem.starts_with("-----BEGIN ENCRYPTED PRIVATE KEY-----"));
        assert_eq!(unlock(&pem, "password").unwrap().to_bytes(), k.to_bytes());
        assert!(unlock(&pem, "Password").is_err());
        let text = format!("# note\nrelease {}\nbackup -\ntest -\n", Hex(k.verifying_key().as_bytes()));
        let keys = Keys::parse(&text);
        assert!(keys.release == Some(k.verifying_key()) && keys.backup.is_none() && keys.test.is_none());
    }

    #[test]
    fn garbage_is_not_a_package() {
        assert_eq!(head_len(b"STSP"), Ok(None));
        assert_eq!(head_len(b"PK\x03\x04"), Err(Reject::NotPackage));
        assert_eq!(head_len(b"STSPKT1\n\xff\xff\xff\xff"), Err(Reject::NotPackage));
        assert!(build(&Info { model: "a b".into(), ..info() }, &[]).is_err());
        assert!(build(&info(), &[(Role::Main, vec![]), (Role::Main, vec![])]).is_err());
    }
}
