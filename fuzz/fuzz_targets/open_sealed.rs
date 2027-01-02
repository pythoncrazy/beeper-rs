//! Fuzz the envelope decryption of the secrets at rest: the fuzz bytes are split into the salt, the nonce, the
//! ciphertext, and the passphrase, and `open` is asked to open the result.
//!
//! Most inputs fail the shape check quickly (an empty salt, a nonce that is not 12 bytes, or a ciphertext shorter
//! than the tag), so the fuzzer spends its time on the validation and the AES-GCM open rather than on the
//! passphrase derivation, which is deliberately slow.

#![no_main]
use beeper_core::secret_store::{open, SealedSecret};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let q = data.len() / 4;
    let sealed = SealedSecret { salt: data[..q].to_vec(), nonce: data[q..2 * q].to_vec(), ciphertext: data[2 * q..3 * q].to_vec() };
    let _ = open(&sealed, &data[3 * q..]);
});
