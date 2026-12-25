//! Operator PIN: keeps settings, updates and typed commands on this device behind a short number. Cutting, jogging and
//! STOP never ask for it. It is a barrier on the screen only: someone else with a paired device or a USB cable is not stopped by it.

use crate::auth::{derive, proves};
use crate::remote::random;

/// Unlocked for this long (seconds).
pub const OPEN_S: f64 = 600.0;

const SALT: usize = 16;

pub fn valid(pin: &str) -> bool {
    (4..=8).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit())
}

/// What is kept instead of the PIN: a random salt and the digest made with it.
pub fn seal(pin: &str) -> Vec<u8> {
    let salt: [u8; SALT] = random();
    [&salt[..], &derive(pin.as_bytes(), "operator", &salt, &[0; SALT])].concat()
}

pub fn opens(sealed: &[u8], pin: &str) -> bool {
    sealed.split_first_chunk::<SALT>().is_some_and(|(salt, digest)| proves(pin.as_bytes(), "operator", salt, &[0; SALT], digest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_pin_opens() {
        let s = seal("1234");
        assert!(opens(&s, "1234"));
        assert!(!opens(&s, "1235") && !opens(&s, "") && !opens(&[], "1234"));
        assert_ne!(s, seal("1234"), "the salt is different every time");
        assert!(valid("1234") && valid("12345678"));
        assert!(!valid("123") && !valid("123456789") && !valid("12a4"));
    }
}
