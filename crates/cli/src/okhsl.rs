//! OKLab / OKHSL ↔ sRGB 转换（#112-P5a，业主裁决「按 pi-agent 配色」）。
//!
//! Björn Ottosson 参考实现的 Rust 移植（MIT），源：`@earendil-works/pi-tui`
//! `dist/oklab.js`（pi-agent 同源逐常量移植）——pi 的 OKHSL 色值在此换算为 sRGB。
//! 运算次序与源实现一致（f64 同 IEEE 双精度，结果与 JS 位级一致）。

/// sRGB 通道（0-255，rounded，出界通道裁剪）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Srgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

const LINEAR_SRGB_TO_LMS: [[f64; 3]; 3] = [
    [0.4122214694707629, 0.5363325372617349, 0.0514459932675022],
    [0.2119034958178251, 0.6806995506452344, 0.1073969535369405],
    [0.0883024591900564, 0.2817188391361215, 0.6299787016738222],
];
const LMS_TO_LAB: [[f64; 3]; 3] = [
    [0.210454268309314, 0.793617774702305, -0.0040720430116193],
    [1.9779985324311684, -2.42859224204858, 0.450593709617411],
    [0.0259040424655478, 0.7827717124575296, -0.8086757549230774],
];
const LAB_TO_LMS: [[f64; 3]; 3] = [
    [1.0, 0.3963377773761749, 0.2158037573099136],
    [1.0, -0.1055613458156586, -0.0638541728258133],
    [1.0, -0.0894841775298119, -1.2914855480194092],
];
const LMS_TO_LINEAR_SRGB: [[f64; 3]; 3] = [
    [
        4.076_741_636_075_958,
        -3.307_711_539_258_063,
        0.2309699031821043,
    ],
    [
        -1.2684379732850315,
        2.609_757_349_287_688,
        -0.341319376002657,
    ],
    [-0.0041960761386756, -0.7034186179359362, 1.7076146940746117],
];
/// 每 sRGB 通道最先裁剪的 (a, b) 半平面 + 该处最大饱和度的多项式拟合。
const SATURATION_FIT: [([f64; 2], [f64; 5]); 3] = [
    (
        [-1.8817031, -0.80936501],
        [1.19086277, 1.76576728, 0.59662641, 0.75515197, 0.56771245],
    ),
    (
        [1.8144408, -1.19445267],
        [0.73956515, -0.45954404, 0.08285427, 0.12541073, -0.14503204],
    ),
    (
        [0.13110758, 1.81333971],
        [1.35733652, -0.00915799, -1.1513021, -0.50559606, 0.00692167],
    ),
];
const K1: f64 = 0.206;
const K2: f64 = 0.03;
const K3: f64 = (1.0 + K1) / (1.0 + K2);

fn matmul(m: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

/// Oklab 明度 → OKHSL 明度。
#[must_use]
pub fn oklab_to_okhsl_lightness(x: f64) -> f64 {
    0.5 * (K3 * x - K1 + ((K3 * x - K1) * (K3 * x - K1) + 4.0 * K2 * K3 * x).sqrt())
}

/// OKHSL 明度 → Oklab 明度。
fn okhsl_to_oklab_lightness(x: f64) -> f64 {
    (x * x + K1 * x) / (K3 * (x + K2))
}

/// sRGB 传递函数：线性 → 编码（0-1）。
fn linear_to_srgb(value: f64) -> f64 {
    if value > 0.0031308 {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    } else {
        12.92 * value
    }
}

/// sRGB 传递函数：编码 → 线性（0-1）。
fn srgb_to_linear(value: f64) -> f64 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// Oklab [L, a, b] → 线性 sRGB [r, g, b]（0-1，可出 gamut）。
fn oklab_to_linear_srgb(lab: [f64; 3]) -> [f64; 3] {
    let lms = matmul(LAB_TO_LMS, lab).map(|v| v.powi(3));
    matmul(LMS_TO_LINEAR_SRGB, lms)
}

/// 线性 sRGB [r, g, b] → Oklab [L, a, b]。
fn linear_srgb_to_oklab(rgb: [f64; 3]) -> [f64; 3] {
    let lms = matmul(LINEAR_SRGB_TO_LMS, rgb).map(f64::cbrt);
    matmul(LMS_TO_LAB, lms)
}

/// sRGB 通道（0-255）→ Oklab [L, a, b]。
#[must_use]
pub fn rgb_to_oklab(c: Srgb) -> [f64; 3] {
    linear_srgb_to_oklab([
        srgb_to_linear(f64::from(c.r) / 255.0),
        srgb_to_linear(f64::from(c.g) / 255.0),
        srgb_to_linear(f64::from(c.b) / 255.0),
    ])
}

/// 线性 sRGB → sRGB 通道（0-255，rounded，出界裁剪）。
fn linear_to_srgb255(linear: [f64; 3]) -> Srgb {
    let ch = |v: f64| {
        let clamped = linear_to_srgb(v).clamp(0.0, 1.0);
        (clamped * 255.0).round() as u8
    };
    Srgb {
        r: ch(linear[0]),
        g: ch(linear[1]),
        b: ch(linear[2]),
    }
}

/// 每个体立方根 LMS 分量沿色度方向 (a, b) 的变化率。
fn lms_slopes(a: f64, b: f64) -> [f64; 3] {
    [
        LAB_TO_LMS[0][1] * a + LAB_TO_LMS[0][2] * b,
        LAB_TO_LMS[1][1] * a + LAB_TO_LMS[1][2] * b,
        LAB_TO_LMS[2][1] * a + LAB_TO_LMS[2][2] * b,
    ]
}

/// 色相 (a, b) 在 sRGB 内的最大饱和度（C/L）：多项式拟合 + 一步 Halley。
fn max_saturation(a: f64, b: f64) -> f64 {
    // findIndex 语义：index==2 或 x*a+y*b>1 的首个下标。
    let mut channel = 2;
    for (i, row) in SATURATION_FIT.iter().enumerate().take(2) {
        if row.0[0] * a + row.0[1] * b > 1.0 {
            channel = i;
            break;
        }
    }
    let k = SATURATION_FIT[channel].1;
    let weights = LMS_TO_LINEAR_SRGB[channel];
    let saturation = k[0] + k[1] * a + k[2] * b + k[3] * a * a + k[4] * a * b;
    let slopes = lms_slopes(a, b);
    let base = [
        1.0 + saturation * slopes[0],
        1.0 + saturation * slopes[1],
        1.0 + saturation * slopes[2],
    ];
    let dot = |v: [f64; 3]| weights[0] * v[0] + weights[1] * v[1] + weights[2] * v[2];
    let f = dot([base[0].powi(3), base[1].powi(3), base[2].powi(3)]);
    let f1 = dot([
        3.0 * slopes[0] * base[0] * base[0],
        3.0 * slopes[1] * base[1] * base[1],
        3.0 * slopes[2] * base[2] * base[2],
    ]);
    let f2 = dot([
        6.0 * slopes[0] * slopes[0] * base[0],
        6.0 * slopes[1] * slopes[1] * base[1],
        6.0 * slopes[2] * slopes[2] * base[2],
    ]);
    saturation - (f * f1) / (f1 * f1 - 0.5 * f * f2)
}

/// 色相 (a, b) 最饱和 sRGB 色的 Oklab 明度与色度。
fn cusp(a: f64, b: f64) -> (f64, f64) {
    let saturation = max_saturation(a, b);
    let lin = oklab_to_linear_srgb([1.0, saturation * a, saturation * b]);
    let max_ch = lin[0].max(lin[1]).max(lin[2]);
    let lightness = (1.0 / max_ch).cbrt();
    (lightness, lightness * saturation)
}

/// 常明度线在 `lightness` 处离开 sRGB gamut 的色度。
fn max_chroma(a: f64, b: f64, lightness: f64, cusp: (f64, f64)) -> f64 {
    let (cusp_l, cusp_c) = cusp;
    if lightness <= cusp_l {
        return cusp_c * lightness / cusp_l;
    }
    // 上半：三角边，再对各触顶通道做一步 Halley。
    let t = cusp_c * (lightness - 1.0) / (cusp_l - 1.0);
    let slopes = lms_slopes(a, b);
    let lms = [
        lightness + t * slopes[0],
        lightness + t * slopes[1],
        lightness + t * slopes[2],
    ];
    let cubes = [lms[0].powi(3), lms[1].powi(3), lms[2].powi(3)];
    let first = [
        3.0 * slopes[0] * lms[0] * lms[0],
        3.0 * slopes[1] * lms[1] * lms[1],
        3.0 * slopes[2] * lms[2] * lms[2],
    ];
    let second = [
        6.0 * slopes[0] * slopes[0] * lms[0],
        6.0 * slopes[1] * slopes[1] * lms[1],
        6.0 * slopes[2] * slopes[2] * lms[2],
    ];
    let mut min_step = f64::MAX;
    for row in &LMS_TO_LINEAR_SRGB {
        let dot = |v: [f64; 3]| row[0] * v[0] + row[1] * v[1] + row[2] * v[2];
        let f = dot(cubes) - 1.0;
        let f1 = dot(first);
        let f2 = dot(second);
        let u = f1 / (f1 * f1 - 0.5 * f * f2);
        let step = if u >= 0.0 { -f * u } else { f64::MAX };
        min_step = min_step.min(step);
    }
    t + min_step
}

/// OKHSL 在明度 L、色相 (a, b) 的色度参考点：[c0, cMid, cMax]。
fn chroma_stops(l: f64, a: f64, b: f64) -> [f64; 3] {
    let peak = cusp(a, b);
    let c_max = max_chroma(a, b, l, peak);
    let k = c_max / (l * (peak.1 / peak.0)).min((1.0 - l) * (peak.1 / (1.0 - peak.0)));
    let mid_s = 0.11516993
        + 1.0
            / (7.4477897
                + 4.1590124 * b
                + a * (-2.19557347
                    + 1.75198401 * b
                    + a * (-2.13704948 - 10.02301043 * b
                        + a * (-4.24894561 + 5.38770819 * b + 4.69891013 * a))));
    let mid_t = 0.11239642
        + 1.0
            / (1.6132032 - 0.68124379 * b
                + a * (0.40370612
                    + 0.90148123 * b
                    + a * (-0.27087943
                        + 0.6122399 * b
                        + a * (0.00299215 - 0.45399568 * b - 0.14661872 * a))));
    let c_mid = 0.9
        * k
        * (1.0 / (1.0 / (l * mid_s).powi(4) + 1.0 / ((1.0 - l) * mid_t).powi(4)))
            .sqrt()
            .sqrt();
    let c0 = (1.0 / (1.0 / (l * 0.4).powi(2) + 1.0 / ((1.0 - l) * 0.8).powi(2))).sqrt();
    [c0, c_mid, c_max]
}

/// OKHSL → sRGB 通道（0-255，rounded，出界裁剪）。
/// `hue` 度；`saturation`/`lightness` 0-1。
#[must_use]
pub fn okhsl_to_rgb(hue: f64, saturation: f64, lightness: f64) -> Srgb {
    let l = okhsl_to_oklab_lightness(lightness);
    let mut lab = [l, 0.0, 0.0];
    if l > 0.0 && l < 1.0 && saturation > 0.0 {
        let angle = 2.0 * std::f64::consts::PI * (hue.rem_euclid(360.0)) / 360.0;
        let (a, b) = (angle.cos(), angle.sin());
        let [c0, c_mid, c_max] = chroma_stops(l, a, b);
        // 色度从 0 经 s=0.8 处的 cMid 升至 s=1 处的 cMax。
        let chroma = if saturation < 0.8 {
            let t = 1.25 * saturation;
            let k1 = 0.8 * c0;
            (t * k1) / (1.0 - (1.0 - k1 / c_mid) * t)
        } else {
            let t = 5.0 * (saturation - 0.8);
            let k1 = 0.2 * c_mid * c_mid * 1.25 * 1.25 / c0;
            c_mid + (t * k1) / (1.0 - (1.0 - k1 / (c_max - c_mid)) * t)
        };
        lab = [l, chroma * a, chroma * b];
    }
    linear_to_srgb255(oklab_to_linear_srgb(lab))
}

/// OKHSL 入口（pi-tui `okhslColor` 同名语义）。
#[must_use]
pub fn okhsl_color(h: f64, s: f64, l: f64) -> Srgb {
    okhsl_to_rgb(h, s, l)
}

/// sRGB 通道 → OKHSL。`h` 度（灰色为 0），`s`/`l` 0-1。
#[must_use]
pub fn rgb_to_okhsl(c: Srgb) -> (f64, f64, f64) {
    let lab = rgb_to_oklab(c);
    let chroma = lab[1].hypot(lab[2]);
    let lightness = oklab_to_okhsl_lightness(lab[0]);
    if chroma < 1e-9 || lightness <= 0.0 || lightness >= 1.0 {
        return (0.0, 0.0, lightness);
    }
    let hue = lab[2].atan2(lab[1]).to_degrees().rem_euclid(360.0);
    let [c0, c_mid, c_max] = chroma_stops(lab[0], lab[1] / chroma, lab[2] / chroma);
    let saturation = if chroma < c_mid {
        let k1 = 0.8 * c0;
        0.8 * (chroma / (k1 + (1.0 - k1 / c_mid) * chroma))
    } else {
        let k1 = 0.2 * c_mid * c_mid * 1.25 * 1.25 / c0;
        let offset = chroma - c_mid;
        0.8 + 0.2 * (offset / (k1 + (1.0 - k1 / (c_max - c_mid)) * offset))
    };
    (hue, saturation.clamp(0.0, 1.0), lightness)
}

/// sRGB 通道 → Oklab 明度（pi system 主题的表面明度口径）。
#[must_use]
pub fn oklab_lightness(c: Srgb) -> f64 {
    rgb_to_oklab(c)[0]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 与 pi dark.json 的换算值逐色对齐（node + pi-tui okhslColor 现算烘焙）——
    /// 位级一致（同常量同次序），±1 容差防浮点边界。
    #[test]
    fn matches_pi_dark_theme_hex_values() {
        let cases: [(f64, f64, f64, Srgb); 8] = [
            (
                234.0,
                0.03,
                0.89,
                Srgb {
                    r: 222,
                    g: 224,
                    b: 225,
                },
            ), // text
            (
                229.0,
                0.06,
                0.67,
                Srgb {
                    r: 157,
                    g: 165,
                    b: 169,
                },
            ), // muted
            (
                295.0,
                0.50,
                0.67,
                Srgb {
                    r: 167,
                    g: 152,
                    b: 215,
                },
            ), // violet/accent
            (
                232.0,
                0.54,
                0.67,
                Srgb {
                    r: 105,
                    g: 173,
                    b: 208,
                },
            ), // blue/user
            (
                159.0,
                0.59,
                0.67,
                Srgb {
                    r: 104,
                    g: 183,
                    b: 141,
                },
            ), // green/success
            (
                20.0,
                0.72,
                0.67,
                Srgb {
                    r: 234,
                    g: 127,
                    b: 129,
                },
            ), // red/error
            (
                83.0,
                0.88,
                0.67,
                Srgb {
                    r: 205,
                    g: 154,
                    b: 34,
                },
            ), // yellow/warning
            (
                233.0,
                0.41,
                0.24,
                Srgb {
                    r: 33,
                    g: 59,
                    b: 73,
                },
            ), // blueBg #213b49
        ];
        for (h, s, l, want) in cases {
            let got = okhsl_to_rgb(h, s, l);
            assert!(
                (i32::from(got.r) - i32::from(want.r)).abs() <= 1
                    && (i32::from(got.g) - i32::from(want.g)).abs() <= 1
                    && (i32::from(got.b) - i32::from(want.b)).abs() <= 1,
                "okhsl({h} {s} {l}) = {got:?}，期望 ≈ {want:?}"
            );
        }
    }

    /// 双向往返：sRGB → OKHSL → sRGB 稳定；明度/色相对齐。
    #[test]
    fn rgb_okhsl_roundtrip() {
        let c = Srgb {
            r: 104,
            g: 183,
            b: 141,
        };
        let (h, s, l) = rgb_to_okhsl(c);
        assert!((h - 159.0).abs() < 1.0, "hue {h}");
        assert!((s - 0.59).abs() < 0.02, "sat {s}");
        assert!((l - 0.67).abs() < 0.02, "lightness {l}");
        let back = okhsl_to_rgb(h, s, l);
        assert!((i32::from(back.r) - i32::from(c.r)).abs() <= 1);
        assert!((i32::from(back.g) - i32::from(c.g)).abs() <= 1);
        assert!((i32::from(back.b) - i32::from(c.b)).abs() <= 1);
    }

    /// 高饱和分支（s>0.8 cMid→cMax 段）+ 别名入口 + 边界不炸（s=1/l=0/1）。
    #[test]
    fn high_saturation_branch_and_edges() {
        // 高饱和：dark 主题红 okhsl(20 0.72 0.67) 属中段；取 s=0.95 同色相验证分支非零。
        let mid = okhsl_to_rgb(20.0, 0.72, 0.67);
        let high = okhsl_to_rgb(20.0, 0.95, 0.67);
        assert!(high.r >= mid.r, "高饱和更接近纯红 {high:?} vs {mid:?}");
        let alias = okhsl_color(232.0, 0.54, 0.67);
        assert_eq!(alias, okhsl_to_rgb(232.0, 0.54, 0.67));
        // 边界：不 panic、不 NaN。
        for (h, s, l) in [(0.0, 1.0, 1.0), (0.0, 1.0, 0.0), (720.0, 0.0, 0.5)] {
            let _ = okhsl_to_rgb(h, s, l);
        }
        // 反向高饱和：sRGB → OKHSL 走 s>0.8 分支（鲜红 #ff3040 chroma 超过 cMid）。
        let (h, s, _l) = rgb_to_okhsl(Srgb {
            r: 255,
            g: 48,
            b: 64,
        });
        assert!(s > 0.8, "鲜红应落高饱和分支 s={s} h={h}");
        // 同色相中低饱和对照（中段分支）。
        let (_h2, s2, _l2) = rgb_to_okhsl(Srgb {
            r: 234,
            g: 127,
            b: 129,
        });
        assert!(s2 < 0.8, "粉色应落中段分支 s={s2}");
    }

    /// 灰色（chroma≈0）⇒ hue 0/sat 0；Oklab 明度锚点（黑 0 / 白 1）。
    #[test]
    fn gray_and_lightness_anchors() {
        let (h, s, l) = rgb_to_okhsl(Srgb {
            r: 128,
            g: 128,
            b: 128,
        });
        assert!(h == 0.0 && s == 0.0, "{h} {s}");
        assert!(l > 0.5 && l < 0.6, "{l}");
        assert!(oklab_lightness(Srgb { r: 0, g: 0, b: 0 }).abs() < 1e-9);
        assert!(
            (oklab_lightness(Srgb {
                r: 255,
                g: 255,
                b: 255
            }) - 1.0)
                .abs()
                < 1e-9
        );
    }
}
