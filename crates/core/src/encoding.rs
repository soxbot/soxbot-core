//! 零依赖编码原语（#125 MM-1 / ADR-021 §6）：base64 与 SHA-256。
//!
//! **为什么自实现**：本仓各只用到一个函数面（电缆编码 / 内容指纹），为此引 crate 不划算，
//! 且 ADR-017 要求新依赖先报业主批准。两者都有**公开测试向量**（RFC 4648 §10 / FIPS 180-4
//! 示例）⇒ 正确性可机械验真，不靠"看着对"。
//!
//! **边界（不得读作"已证明安全"）**：本实现面向**非对抗性**用途（编码往返 / 内容指纹），
//! 未做常量时间优化（SHA-256 只用于完整性指纹，不处理机密材料）。

/// 模块名（`core::lib::EXTRA_MODULES` 同款惯例）。
pub const NAME: &str = "encoding";

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// base64 编码（标准字母表 + `=` padding）。
#[must_use]
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(B64_TABLE[((n >> 18) & 63) as usize] as char);
        out.push(B64_TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if c.len() > 1 {
            B64_TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            B64_TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// base64 解码（标准字母表；**容忍**行内空白与 `\r`/`\n`）。
///
/// 非法字符、非法长度（`len % 4 == 1`）、错误的 padding ⇒ `Err(原因)`（fail-loud，不猜）。
pub fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let mut pad = 0usize;
    for ch in s.chars() {
        if ch.is_ascii_whitespace() {
            continue;
        }
        if ch == '=' {
            pad += 1;
            continue;
        }
        if pad > 0 {
            return Err(crate::i18n::Key::EncB64AfterPad
                .render(crate::i18n::Lang::Zh, &[&format!("{ch:?}", ch = ch)]));
        }
        let v = match ch {
            'A'..='Z' => ch as u32 - 'A' as u32,
            'a'..='z' => ch as u32 - 'a' as u32 + 26,
            '0'..='9' => ch as u32 - '0' as u32 + 52,
            '+' => 62,
            '/' => 63,
            other => {
                return Err(crate::i18n::Key::EncB64BadChar.render(
                    crate::i18n::Lang::Zh,
                    &[&format!("{other:?}", other = other)],
                ));
            }
        };
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xFF) as u8);
        }
    }
    if pad > 2 {
        return Err(
            crate::i18n::Key::EncB64TooMuchPad.render(crate::i18n::Lang::Zh, &[&pad.to_string()])
        );
    }
    if bits >= 6 {
        return Err(crate::i18n::Key::EncB64BadLen
            .get(crate::i18n::Lang::Zh)
            .into());
    }
    Ok(out)
}

/// SHA-256 原始 32 字节（FIPS 180-4）。
///
/// 与 [`sha256_hex`] 同源：十六进制是它的编码。OAuth PKCE 的 `code_challenge`
/// = `base64url(sha256(code_verifier))`，需要的是**原始摘要字节**，不是十六进制串。
#[must_use]
pub fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];
    // 填充：`0x80` + 若干 `0` 至 len%64==56 + 大端 64 位比特长度。
    let bit_len = (bytes.len() as u64).wrapping_mul(8);
    let mut data = bytes.to_vec();
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in data.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, wi) in w.iter_mut().take(16).enumerate() {
            *wi = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d) = (h[0], h[1], h[2], h[3]);
        let (mut e, mut f, mut g, mut hh) = (h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (hi, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *hi = hi.wrapping_add(v);
        }
    }
    let mut out = [0u8; 32];
    for (i, x) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

/// SHA-256（FIPS 180-4）⇒ 小写十六进制（64 字符）。
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(64);
    for b in sha256_bytes(bytes) {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// base64url（RFC 4648 §5：字母表 `-_`，**无 `=` padding**）编码。
///
/// PKCE `code_challenge` 与 `code_verifier` 都要求这个编码（`base64url_no_pad`）。
#[must_use]
pub fn base64url_encode_nopad(bytes: &[u8]) -> String {
    base64_encode(bytes)
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_")
}

/// base64url（RFC 4648 §5）解码——[`base64url_encode_nopad`] 的逆。
///
/// 接受**无 padding** 与带 padding 两种形态；字母表 `-_` 换成 `+/` 后走
/// [`base64_decode`]。
///
/// # Errors
/// 非法字符 / 非法长度（与 [`base64_decode`] 同口径）。
pub fn base64url_decode_nopad(s: &str) -> Result<Vec<u8>, String> {
    let normalized = s.trim().replace('-', "+").replace('_', "/");
    base64_decode(&normalized)
}

/// SHA-256 轮常数（FIPS 180-4 §4.2.2）。

/// SHA-256 轮常数（FIPS 180-4 §4.2.2）。
#[rustfmt::skip]
const K: [u32; 64] = [
    0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1,
    0x923f_82a4, 0xab1c_5ed5, 0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3,
    0x72be_5d74, 0x80de_b1fe, 0x9bdc_06a7, 0xc19b_f174, 0xe49b_69c1, 0xefbe_4786,
    0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f, 0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da,
    0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7, 0xc6e0_0bf3, 0xd5a7_9147,
    0x06ca_6351, 0x1429_2967, 0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc, 0x5338_0d13,
    0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85, 0xa2bf_e8a1, 0xa81a_664b,
    0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070,
    0x19a4_c116, 0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a,
    0x5b9c_ca4f, 0x682e_6ff3, 0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208,
    0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7, 0xc671_78f2,
];

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 4648 §10 公开测试向量。
    #[test]
    fn base64_matches_rfc4648_vectors() {
        for (raw, want) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64_encode(raw.as_bytes()), want, "编码 raw={raw:?}");
            assert_eq!(
                base64_decode(want).expect("解码"),
                raw.as_bytes(),
                "解码 want={want:?}"
            );
        }
        assert_eq!(base64_encode(&[0x00, 0xFF, 0x10]), "AP8Q");
    }

    /// 解码：容忍空白；非法字符 / padding 错位 ⇒ fail-loud。
    #[test]
    fn base64_decode_tolerates_whitespace_and_rejects_garbage() {
        assert_eq!(base64_decode("Zm9v\nYmFy\r\n").expect("含换行"), b"foobar");
        assert_eq!(base64_decode("  Zm9v  ").expect("含空格"), b"foo".to_vec());
        for bad in ["Zm9v!", "Z", "Zg===", "Zg==Z", "中文"] {
            assert!(base64_decode(bad).is_err(), "必须拒绝：{bad:?}");
        }
    }

    /// FIPS 180-4 示例向量（含**填充边界**：55/56 字节跨块）。
    #[test]
    fn sha256_matches_fips_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // 56 字节 ⇒ 填充必然溢出到第二块（边界）。
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // 长度字段 / 整块边界（64 字节 ⇒ 恰好跨块后的填充）。
        assert_eq!(
            sha256_hex(&[0xABu8; 64]),
            "ec65c8798ecf95902413c40f7b9e6d4b0068885f5f324aba1f9ba1c8e14aea61"
        );
    }

    /// RFC 7636 附录 B 的公开 PKCE 向量：`code_verifier` → `code_challenge`。
    #[test]
    fn pkce_challenge_matches_rfc7636_vector() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let want = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert_eq!(
            base64url_encode_nopad(&sha256_bytes(verifier.as_bytes())),
            want
        );
        // base64url 无 padding：不得出现 `=` / `+` / `/`。
        assert!(!base64url_encode_nopad(&[0xFB, 0xFF]).contains('='));
        assert_eq!(base64url_encode_nopad(&[0xFB, 0xFF]), "-_8");
    }

    /// 往返：随机化字节面（含二进制全值）逐字节等价。
    #[test]
    fn base64_roundtrip_all_byte_values() {
        let all: Vec<u8> = (0..=255u8).collect();
        for n in 0..=all.len() {
            let slice = &all[..n];
            let enc = base64_encode(slice);
            assert_eq!(base64_decode(&enc).expect("解码"), slice, "n={n}");
        }
    }
}
