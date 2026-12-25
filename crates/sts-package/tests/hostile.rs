//! A damaged or made-up package file is refused, never a crash. A fixed seed: a failure repeats.

use sts_package::{Identity, Keys, head_len, open, read};

#[test]
fn garbage_is_not_a_package() {
    let mut state = 0x5157_1704_u64;
    let mut below = move |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        usize::try_from(state % n.max(1) as u64).unwrap_or(0)
    };
    let text = "model sts17\nboard r1\nkind test\nversion 1\ncounter 1\npart pico 5 0000000000000000000000000000000000000000000000000000000000000000\n";
    let keys = Keys { release: None, backup: None, test: None };
    let me = Identity { model: "sts17".into(), board: "r1".into(), sale: false, counter: 0 };
    for _ in 0..200_000 {
        // A header with a believable length, then damaged
        let mut text = text.as_bytes().to_vec();
        for _ in 0..below(4) {
            let at = below(text.len());
            text[at] = below(256).to_le_bytes()[0];
        }
        let mut b = b"STSPKT1\n".to_vec();
        b.extend(u32::try_from(text.len()).unwrap_or(0).to_le_bytes());
        b.extend(&text);
        b.extend([0; 64]);
        for _ in 0..below(3) {
            let at = below(b.len().max(1));
            match below(2) {
                0 => b.truncate(at),
                _ => {
                    if let Some(x) = b.get_mut(at) {
                        *x = below(256).to_le_bytes()[0];
                    }
                }
            }
        }
        let tried = std::panic::catch_unwind(|| {
            let _ = (head_len(&b), read(&b), open(&b, &keys, &me));
        });
        assert!(tried.is_ok(), "crashed on {b:?}");
    }
}
