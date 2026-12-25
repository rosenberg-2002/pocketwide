//! The receiver's stable identity, so the iPhone sees the same one each time: an Ed25519 key and a
//! locally administered MAC, kept in `airplay.txt` in the app's folder.

use std::path::Path;

use ed25519_dalek::SigningKey;

pub struct Identity {
    pub key: SigningKey,
    /// "AA:BB:CC:DD:EE:FF"
    pub mac: String,
}

impl Identity {
    /// Reads the file, or makes a new identity and saves it.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join("airplay.txt");
        let read = || {
            let text = std::fs::read_to_string(&path).ok()?;
            let (seed, mac) = text.trim().split_once(' ')?;
            if seed.len() != 64 || !seed.bytes().all(|b| b.is_ascii_hexdigit()) || mac.len() != 17 || !mac.is_ascii() {
                return None;
            }
            let seed: [u8; 32] = super::hex(seed).try_into().ok()?;
            Some(Self { key: SigningKey::from_bytes(&seed), mac: mac.into() })
        };
        if let Some(id) = read() {
            return id;
        }
        let seed: [u8; 32] = rand::random();
        let mut mac: [u8; 6] = rand::random();
        mac[0] = (mac[0] | 0x02) & 0xFE; // locally administered, unicast
        let mac = mac.map(|b| format!("{b:02X}")).join(":");
        let hex: String = seed.iter().map(|b| format!("{b:02x}")).collect();
        if let Err(e) = std::fs::write(&path, format!("{hex} {mac}")) {
            say!("airplay: identity not saved: {e}");
        }
        Self { key: SigningKey::from_bytes(&seed), mac }
    }

    /// The public key iOS pins (`pk`).
    pub fn pk(&self) -> [u8; 32] {
        self.key.verifying_key().to_bytes()
    }
}

#[test]
fn identity_is_made_once_and_survives_a_broken_file() {
    let dir = std::env::temp_dir().join(format!("pocketwide-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("airplay.txt"), "nonsense").unwrap();
    let (a, b) = (Identity::load(&dir), Identity::load(&dir));
    assert_eq!((a.pk(), &a.mac), (b.pk(), &b.mac));
    assert_eq!(u8::from_str_radix(&a.mac[..2], 16).unwrap() & 3, 2);
    let _ = std::fs::remove_dir_all(dir);
}
