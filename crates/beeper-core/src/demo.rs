//! Isolation for the `--demo` account. The demo store never uses a globally known API token, and a marker file
//! keeps demo detection stable even after its random token is rotated.

use ring::rand::{SecureRandom, SystemRandom};

/// Written beside the database of a demo store. Its presence, not a token value, marks a demo profile.
pub const DEMO_MARKER: &str = "demo";

/// The token used by demo stores before this isolation. It is only a migration sentinel, never a valid login.
pub const LEGACY_DEMO_TOKEN: &str = "bp_tok_beeper_rs_default_secret";

pub fn new_access_token() -> String {
    random_token("bp_tok_demo")
}

fn random_token(prefix: &str) -> String {
    let mut bytes = [0u8; 24];
    SystemRandom::new().fill(&mut bytes).expect("system randomness for a demo token");
    let mut out = String::with_capacity(prefix.len() + bytes.len() * 2);
    out.push_str(prefix);
    out.push('_');
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_tokens_are_random_and_not_the_legacy_sentinel() {
        let a = new_access_token();
        let b = new_access_token();
        assert_ne!(a, b);
        assert!(a.starts_with("bp_tok_demo_"));
        assert_ne!(a, LEGACY_DEMO_TOKEN);
    }
}
