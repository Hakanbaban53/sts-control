//! Releases of the app itself (desktop and phone): a signed text file that goes out with each one and names its files.
//!
//! ```text
//! sts-app 1
//! version 0.2.0
//! file deb-x64 steels-control-0.2.0-linux-x64.deb 24117248 <sha256>
//! signature <hex>
//! ```
//! The signature covers every line above it. The first line keeps it apart from what the same kind of key signs for the machine's boards.
//! Lines and words this version does not know are skipped, so that a later release can say more without shutting old versions out.
//!
//! The key is one of its own (`app` in `packaging/update/keys.txt`): it is used on GitHub, and whoever gets hold of it there must not be
//! able to sign anything a machine would install.

use crate::{KEYS, Reject, unhex};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use ed25519_dalek::Signature;
pub use ed25519_dalek::VerifyingKey;

const FIRST: &str = "sts-app 1\n";
const LAST: &str = "signature ";
/// What the app is called.
pub const NAME: &str = "Steels Control";
/// The same in the names of packages, files and folders.
pub const ID: &str = "steels-control";
/// Name of the list among the files of a release.
pub const LIST: &str = "steels-control.sig";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    /// How it is installed and for which processor: `deb-x64`.
    pub kind: String,
    pub name: String,
    pub len: u64,
    pub sha256: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub files: Vec<File>,
}

impl Release {
    pub fn file(&self, kind: &str) -> Option<&File> {
        self.files.iter().find(|f| f.kind == kind)
    }
}

/// The keys this build believes. More than one while a key is being replaced.
pub fn keys() -> Vec<VerifyingKey> {
    KEYS.lines().filter_map(|l| VerifyingKey::from_bytes(&unhex(l.strip_prefix("app ")?.trim())?).ok()).collect()
}

/// Checks the signature first, then reads the list.
pub fn open(text: &str, keys: &[VerifyingKey]) -> Result<Release, Reject> {
    if !text.starts_with(FIRST) {
        return Err(Reject::NotPackage);
    }
    let at = text.rfind(LAST).filter(|at| text[..*at].ends_with('\n')).ok_or(Reject::NotPackage)?;
    let (signed, last) = text.split_at(at);
    let sig = Signature::from_bytes(&unhex(last[LAST.len()..].trim_end()).ok_or(Reject::NotPackage)?);
    if !keys.iter().any(|k| k.verify_strict(signed.as_bytes(), &sig).is_ok()) {
        return Err(Reject::Signature);
    }
    let version = signed.lines().find_map(|l| l.strip_prefix("version ")).ok_or(Reject::NotPackage)?.to_string();
    let files = signed.lines().filter_map(|l| {
        let mut w = l.strip_prefix("file ")?.split(' ');
        let (kind, name) = (w.next()?.to_string(), w.next().filter(|n| plain(n))?.to_string());
        Some(File { kind, name, len: w.next()?.parse().ok()?, sha256: unhex(w.next()?)? })
    });
    Ok(Release { version, files: files.collect() })
}

/// The name becomes a file on the user's disk: nothing in it may lead to another folder.
fn plain(name: &str) -> bool {
    !name.is_empty() && !name.starts_with(['.', '-']) && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

#[cfg(feature = "sign")]
pub fn sign(r: &Release, key: &crate::sign::SigningKey) -> Result<String, String> {
    use ed25519_dalek::Signer;
    let mut text = format!("{FIRST}version {}\n", r.version);
    for f in &r.files {
        if !plain(&f.name) || f.kind.contains([' ', '\n']) {
            return Err(format!("\"{}\": only letters, digits, dot, dash and underscore", f.name));
        }
        text += &format!("file {} {} {} {}\n", f.kind, f.name, f.len, crate::Hex(&f.sha256));
    }
    let sig = key.sign(text.as_bytes());
    Ok(text + LAST + &crate::Hex(&sig.to_bytes()).to_string() + "\n")
}

#[cfg(all(test, feature = "sign"))]
mod tests {
    use super::*;
    use crate::sign::new_key;

    fn release() -> Release {
        let file = |kind: &str, name: &str| File { kind: kind.into(), name: name.into(), len: 5, sha256: [7; 32] };
        Release { version: "0.2.0".into(), files: vec![file("deb-x64", "a-0.2.0.deb"), file("apk-arm64", "a_0.2.0.apk")] }
    }

    #[test]
    fn a_signed_list_comes_back_as_it_was() {
        let k = new_key();
        let text = sign(&release(), &k).unwrap();
        let r = open(&text, &[new_key().verifying_key(), k.verifying_key()]).unwrap();
        assert_eq!((r.file("deb-x64").map(|f| f.name.as_str()), r.file("rpm-x64")), (Some("a-0.2.0.deb"), None));
        assert_eq!(r, release());
    }

    #[test]
    fn a_changed_list_or_another_key_is_refused() {
        let k = new_key();
        let (text, keys) = (sign(&release(), &k).unwrap(), [k.verifying_key()]);
        assert_eq!(open(&text, &[]), Err(Reject::Signature), "nothing is installed while there is no key");
        assert_eq!(open(&text, &[new_key().verifying_key()]), Err(Reject::Signature));
        for i in 0..text.len() - 1 {
            let mut b = text.clone().into_bytes();
            b[i] ^= 1;
            let r = String::from_utf8(b).map_or(Err(Reject::NotPackage), |t| open(&t, &keys));
            assert!(r.is_err(), "byte {i}");
        }
        // A line put in after the signature is not signed
        assert!(open(&(text.clone() + "file x y 1 00\n"), &keys).is_err());
        assert_eq!(open("", &keys), Err(Reject::NotPackage));
    }

    #[test]
    fn a_later_release_may_say_more() {
        use ed25519_dalek::Signer;
        let k = new_key();
        let text = format!("{FIRST}version 9.0.0\nneeds something\nfile deb-x64 a.deb 5 {} more words\nfile rpm-x64 ../a.rpm 5 {}\n", "07".repeat(32), "07".repeat(32));
        let text = format!("{text}{LAST}{}", crate::Hex(&k.sign(text.as_bytes()).to_bytes()));
        let r = open(&text, &[k.verifying_key()]).unwrap();
        assert_eq!(r.files.len(), 1, "a name that leads to another folder is no file");
    }

    #[test]
    fn a_board_package_and_a_list_do_not_pass_for_each_other() {
        let k = new_key();
        let text = sign(&release(), &k).unwrap();
        assert_eq!(crate::head_len(text.as_bytes()), Err(Reject::NotPackage));
    }
}
