//! The fixed-point basic operators of TS 26.073 (`basicop2.c`), saturating as there: tested
//! against the reference on random and extreme operands. Without its overflow flag, which only
//! two places read, each with its own detection: `syn_filt` (returns it) and `g_pitch`.
//! Derived from opencore-amr 0.1.6 (Apache-2.0).

pub const MAX_32: i32 = i32::MAX;
pub const MIN_32: i32 = i32::MIN;
pub const MAX_16: i16 = i16::MAX;
pub const MIN_16: i16 = i16::MIN;

/// `add_16`
#[inline(always)]
pub fn add(var1: i16, var2: i16) -> i16 {
    var1.saturating_add(var2)
}

/// `sub`
#[inline(always)]
pub fn sub(var1: i16, var2: i16) -> i16 {
    var1.saturating_sub(var2)
}

/// `shl`, as TS 26.073 `basicop2.c` (a negative count is `shr`, so it keeps the sign; a count
/// above 15 saturates any non-zero input).
#[inline(always)]
pub fn shl(var1: i16, var2: i16) -> i16 {
    if var2 < 0 {
        shr(var1, -(var2.max(-16)))
    } else if var2 > 15 {
        if var1 == 0 { 0 } else { (var1 >> 15) ^ MAX_16 }
    } else {
        let out = (var1 as i32).wrapping_shl(var2 as u32) as i16;
        if (out as i32).wrapping_shr(var2 as u32) != var1 as i32 {
            (var1 >> 15) ^ MAX_16
        } else {
            out
        }
    }
}

/// `shr`
#[inline(always)]
pub fn shr(var1: i16, var2: i16) -> i16 {
    if var2 >= 0 {
        var1 >> var2.min(15)
    } else {
        shl(var1, -(var2.max(-16)))
    }
}

/// `shr_r`
#[inline(always)]
pub fn shr_r(var1: i16, var2: i16) -> i16 {
    if var2 > 15 {
        return 0;
    }
    let mut out = shr(var1, var2);
    if var2 > 0 && (var1 as i32 & (1i32 << (var2 - 1))) != 0 {
        out = out.wrapping_add(1);
    }
    out
}

/// `mult`
#[inline(always)]
pub fn mult(var1: i16, var2: i16) -> i16 {
    ((var1 as i32 * var2 as i32) >> 15).min(MAX_16 as i32) as i16
}

/// `mult_r`
#[inline(always)]
pub fn mult_r(var1: i16, var2: i16) -> i16 {
    ((var1 as i32 * var2 as i32 + 0x4000) >> 15).min(MAX_16 as i32) as i16
}

/// `L_mult`
#[inline(always)]
pub fn l_mult(var1: i16, var2: i16) -> i32 {
    (var1 as i32 * var2 as i32).saturating_mul(2)
}

/// `L_add`
#[inline(always)]
pub fn l_add(l_var1: i32, l_var2: i32) -> i32 {
    l_var1.saturating_add(l_var2)
}

/// `L_sub`
#[inline(always)]
pub fn l_sub(l_var1: i32, l_var2: i32) -> i32 {
    l_var1.saturating_sub(l_var2)
}

/// `L_mac` = `L_add(l_var3, L_mult(var1, var2))`, as TS 26.073 (opencore skips the
/// saturation when `l_var3` equals the product, and returns `MAX_32` for -32768²).
#[inline(always)]
pub fn l_mac(l_var3: i32, var1: i16, var2: i16) -> i32 {
    let p = l_mult(var1, var2);
    l_add(l_var3, p)
}

/// `xs.fold(init, |s, x| l_mac(s, x, x))` for `init >= 0`: the terms are >= 0, so the saturating
/// chain is the exact sum clamped (one vectorising i64 sum).
#[inline]
pub fn energy(init: i32, xs: &[i16]) -> i32 {
    debug_assert!(init >= 0);
    let sum: i64 = xs.iter().map(|&x| (x as i32 * x as i32) as i64).sum();
    (init as i64 + 2 * sum).min(MAX_32 as i64) as i32
}

/// max |v| (0 for an empty slice), for the fast-path bounds: folded as i16 min/max
/// (`pminsw`/`pmaxsw`; i64 or i32 abs/max of widened lanes stayed scalar or half-width).
#[inline(always)]
pub fn max_abs(v: &[i16]) -> i64 {
    let (lo, hi) = v
        .iter()
        .fold((0i16, 0i16), |(l, h), &c| (l.min(c), h.max(c)));
    (hi as i64).max(-(lo as i64))
}

/// sum |v|, for the fast-path bounds: an i32 sum (exact up to 65,536 elements), widened once.
#[inline(always)]
pub fn sum_abs(v: &[i16]) -> i64 {
    debug_assert!(v.len() <= 1 << 16);
    v.iter().map(|&c| (c as i32).abs()).sum::<i32>() as i64
}

/// `a.zip(b).fold(init, |s, (x, y)| l_mac(s, x, y))`, bit-exact. Fast path: if
/// `|init| + 2 sum |x y| <= MAX_32`, no partial sum (nor product) saturates and the plain
/// (vectorisable) sum is the answer; otherwise the faithful fold.
#[inline]
pub fn l_mac_dot(init: i32, a: &[i16], b: &[i16]) -> i32 {
    let (sum, abs) = a.iter().zip(b).fold((0i64, 0i64), |(s, m), (&x, &y)| {
        let p = x as i64 * y as i64;
        (s + p, m + p.abs())
    });
    if (init as i64).abs() + 2 * abs <= MAX_32 as i64 {
        (init as i64 + 2 * sum) as i32
    } else {
        a.iter().zip(b).fold(init, |s, (&x, &y)| l_mac(s, x, y))
    }
}

/// `L_msu`
#[inline(always)]
pub fn l_msu(l_var3: i32, var1: i16, var2: i16) -> i32 {
    let p = l_mult(var1, var2);
    l_sub(l_var3, p)
}

/// `L_shl`, as TS 26.073 (a negative count is `L_shr`; above 31 saturates).
#[inline(always)]
pub fn l_shl(l_var1: i32, var2: i16) -> i32 {
    if var2 > 31 {
        if l_var1 == 0 {
            0
        } else {
            (l_var1 >> 31) ^ MAX_32
        }
    } else if var2 > 0 {
        let out = l_var1.wrapping_shl(var2 as u32);
        if out.wrapping_shr(var2 as u32) != l_var1 {
            (l_var1 >> 31) ^ MAX_32
        } else {
            out
        }
    } else {
        l_var1 >> (-(var2 as i32)).min(31)
    }
}

/// `L_shr`, as TS 26.073 (31 or more gives the sign; a negative count is `L_shl`).
#[inline(always)]
pub fn l_shr(l_var1: i32, var2: i16) -> i32 {
    if var2 >= 0 {
        l_var1 >> var2.min(31)
    } else {
        l_shl(l_var1, -(var2.max(-32)))
    }
}

/// `L_shr_r`
#[inline(always)]
pub fn l_shr_r(l_var1: i32, var2: i16) -> i32 {
    if var2 > 31 {
        return 0;
    }
    let mut r = l_shr(l_var1, var2);
    if var2 > 0 && (l_var1 & (1i32 << (var2 - 1))) != 0 {
        r = r.wrapping_add(1);
    }
    r
}

/// The C idiom `x < 0 ? ~((~x) >> n) : x >> n`: an arithmetic shift that rounds negative values
/// towards zero (for an `i16` input the result fits an `i16`).
#[inline(always)]
pub fn neg_shr(x: i32, n: u32) -> i32 {
    if x < 0 { !((!x) >> n) } else { x >> n }
}

/// `negate`
#[inline(always)]
pub fn negate(var1: i16) -> i16 {
    var1.saturating_neg()
}

/// `L_negate`
#[inline(always)]
pub fn l_negate(l_var1: i32) -> i32 {
    l_var1.saturating_neg()
}

/// `abs_s` (opencore's branch-free variant: `abs_s(MIN_16) == MAX_16`).
#[inline(always)]
pub fn abs_s(var1: i16) -> i16 {
    var1.saturating_abs()
}

/// `norm_s`. Negative inputs normalise `~var1` like TS 26.073 `basicop2.c` (opencore's `-var1`
/// gives one less for -2^k, e.g. 14 instead of 15 for -1).
#[inline(always)]
pub fn norm_s(var1: i16) -> i16 {
    if var1 == 0 {
        return 0;
    }
    ((var1 ^ (var1 >> 15)).leading_zeros() as i16) - 1
}

/// `norm_l`. Negative inputs normalise `~l_var1` like TS 26.073 `basicop2.c` (opencore's
/// `-l_var1` gives one less for -2^k, e.g. 30 instead of 31 for -1).
#[inline(always)]
pub fn norm_l(l_var1: i32) -> i16 {
    if l_var1 == 0 {
        return 0;
    }
    ((l_var1 ^ (l_var1 >> 31)).leading_zeros() as i16) - 1
}

/// `pv_round` (`round` in the ETSI code).
#[inline(always)]
pub fn round(l_var1: i32) -> i16 {
    (l_add(l_var1, 0x8000) >> 16) as i16
}

/// `div_s`
pub fn div_s(var1: i16, var2: i16) -> i16 {
    if var1 > var2 || var1 <= 0 {
        return 0;
    }
    if var1 == var2 {
        return MAX_16;
    }
    // The C's 15-step restoring division computes floor(var1 * 2^15 / var2) for
    // 0 < var1 < var2; one hardware divide gives the same quotient.
    (((var1 as i32) << 15) / var2 as i32) as i16
}

/// `extract_h`
#[inline(always)]
pub fn extract_h(l_var1: i32) -> i16 {
    (l_var1 >> 16) as i16
}

/// `L_Extract`: returns `(hi, lo)`.
#[inline(always)]
pub fn l_extract(l_var: i32) -> (i16, i16) {
    let temp = l_var >> 16;
    (temp as i16, ((l_var >> 1) - (temp << 15)) as i16)
}

/// `L_Comp`
#[inline(always)]
pub fn l_comp(hi: i16, lo: i16) -> i32 {
    l_mac((hi as i32) << 16, lo, 1)
}

/// `Mpy_32`.
#[inline(always)]
pub fn mpy_32(hi1: i16, lo1: i16, hi2: i16, lo2: i16) -> i32 {
    let s = l_mac(l_mult(hi1, hi2), mult(hi1, lo2), 1);
    l_mac(s, mult(lo1, hi2), 1)
}

/// `Mpy_32_16`
#[inline(always)]
pub fn mpy_32_16(hi: i16, lo: i16, var2: i16) -> i32 {
    l_mac(l_mult(hi, var2), mult(lo, var2), 1)
}

/// `L_abs` (opencore's branch-free variant: `L_abs(MIN_32) == MAX_32`).
#[inline(always)]
pub fn l_abs(x: i32) -> i32 {
    x.saturating_abs()
}

/// `Div_32`: `L_num / (denom_hi, denom_lo)`, both positive, `L_num < denom`.
pub fn div_32(l_num: i32, denom_hi: i16, denom_lo: i16) -> i32 {
    let approx = div_s(0x3fff, denom_hi);
    let mut result = mpy_32_16(denom_hi, denom_lo, approx);
    result = 0x7fff_ffff - result;
    let (hi, lo) = l_extract(result);
    result = mpy_32_16(hi, lo, approx);
    let (hi, lo) = l_extract(result);
    let (n_hi, n_lo) = l_extract(l_num);
    result = mpy_32(n_hi, n_lo, hi, lo);
    l_shl(result, 2)
}

/// `Mac_32`
#[inline(always)]
pub fn mac_32(l_var3: i32, hi1: i16, lo1: i16, hi2: i16, lo2: i16) -> i32 {
    let mut acc = l_mac(l_var3, hi1, hi2);
    let p = mult(hi1, lo2);
    acc = l_mac(acc, p, 1);
    let p = mult(lo1, hi2);
    l_mac(acc, p, 1)
}

/// `Mac_32_16`
#[inline(always)]
pub fn mac_32_16(l_var3: i32, hi: i16, lo: i16, var2: i16) -> i32 {
    let acc = l_mac(l_var3, hi, var2);
    let p = mult(lo, var2);
    l_mac(acc, p, 1)
}

#[cfg(all(test, oracle))]
#[allow(unsafe_code, clippy::undocumented_unsafe_blocks)]
mod vs_ref {
    //! Differential tests against the TS 26.073 reference (`ref26073-sys`); opencore only where
    //! the reference has no counterpart (`div_s` out of contract: the reference aborts).
    use super::*;
    use crate::testutil::{N, Rng};

    // opencore, for `div_s` outside its contract
    use opencore_sys::div_s as oc_div_s;
    use ref26073_sys::{
        ref_L_Comp, ref_L_Extract, ref_L_add, ref_L_mac, ref_L_msu, ref_L_mult, ref_L_negate,
        ref_L_shl, ref_L_shr, ref_L_shr_r, ref_L_sub, ref_Mac_32, ref_Mac_32_16, ref_Mpy_32,
        ref_Mpy_32_16, ref_abs_s, ref_add, ref_div_s, ref_mult, ref_mult_r, ref_negate, ref_norm_l,
        ref_norm_s, ref_round, ref_shl, ref_shr, ref_shr_r, ref_sub,
    };

    /// Runs `N` random cases; `f` returns (rust, c) results.
    fn diff<T: PartialEq + std::fmt::Debug>(
        name: &str,
        mut f: impl FnMut(&mut Rng) -> (T, T, String),
    ) {
        let mut rng = Rng::new(name.len() as u64 * 7919);
        for _ in 0..N {
            let (r, c, args) = f(&mut rng);
            assert_eq!(r, c, "{name}({args}): rust vs c");
        }
    }

    macro_rules! op2 {
        ($test:ident, $rs:expr, $c:ident, $a:ident, $b:ident) => {
            #[test]
            fn $test() {
                diff(stringify!($test), |g| {
                    let (a, b) = (g.$a(), g.$b());
                    ($rs(a, b), unsafe { $c(a, b) }, format!("{a}, {b}"))
                });
            }
        };
    }
    op2!(add_vs_ref, add, ref_add, i16, i16);
    op2!(sub_vs_ref, sub, ref_sub, i16, i16);
    op2!(shl_vs_ref, shl, ref_shl, i16, shift);
    op2!(shr_vs_ref, shr, ref_shr, i16, shift);
    op2!(shr_r_vs_ref, shr_r, ref_shr_r, i16, shift);
    op2!(mult_vs_ref, mult, ref_mult, i16, i16);
    op2!(mult_r_vs_ref, mult_r, ref_mult_r, i16, i16);
    op2!(l_mult_vs_ref, l_mult, ref_L_mult, i16, i16);
    op2!(l_add_vs_ref, l_add, ref_L_add, i32, i32);
    op2!(l_sub_vs_ref, l_sub, ref_L_sub, i32, i32);
    op2!(l_shl_vs_ref, l_shl, ref_L_shl, i32, shift);
    op2!(l_shr_vs_ref, l_shr, ref_L_shr, i32, shift);
    op2!(l_shr_r_vs_ref, l_shr_r, ref_L_shr_r, i32, shift);
    op2!(l_comp_vs_ref, l_comp, ref_L_Comp, i16, i16);

    #[test]
    fn mac_msu_vs_ref() {
        let mut n = 0u32;
        diff("mac", |g| {
            let (b, c) = (g.i16(), g.i16());
            // Every 4th case: L_var3 == product, where opencore's `> 0` test skipped the
            // saturation (3 * product overflows for |product| > 2^31 / 3).
            n += 1;
            let a = if n.is_multiple_of(4) {
                b as i32 * c as i32
            } else {
                g.i32()
            };
            let c_ = unsafe { (ref_L_mac(a, b, c), ref_L_msu(a, b, c)) };
            (
                (l_mac(a, b, c), l_msu(a, b, c)),
                c_,
                format!("{a}, {b}, {c}"),
            )
        });
    }

    /// `energy` vs the C's `L_mac` chain, on lengths, levels and -32768 samples that saturate or
    /// not.
    #[test]
    fn energy_vs_ref() {
        let mut g = Rng::new(62);
        let (mut sat, mut min) = (0, 0);
        for n in 0..N / 4 {
            let len = (g.u64() % 161) as usize;
            let amp = [0x7fff, 0x3fff, 0x1fff, 0x0fff][n % 4];
            let mut xs: Vec<i16> = (0..len).map(|_| (g.i16() as i32 & amp) as i16).collect();
            if n % 16 == 1 {
                xs.fill(0);
            }
            if len > 0 && n % 8 < 2 {
                xs[(g.u64() % len as u64) as usize] = MIN_16;
                min += 1;
            }
            let init = [0, 256, 1][n % 3];
            let c = xs.iter().fold(init, |s, &x| unsafe { ref_L_mac(s, x, x) });
            sat += (c == MAX_32) as usize;
            assert_eq!(energy(init, &xs), c, "{init} {xs:?}");
        }
        assert!(sat > 500 && min > 500, "{sat} {min}");
    }

    #[test]
    fn unary_vs_ref() {
        diff("unary", |g| {
            let (a, l) = (g.i16(), g.i32());
            let r = (
                negate(a),
                abs_s(a),
                norm_s(a),
                norm_l(l),
                l_negate(l),
                round(l),
            );
            let c = unsafe {
                (
                    ref_negate(a),
                    ref_abs_s(a),
                    ref_norm_s(a),
                    ref_norm_l(l),
                    ref_L_negate(l),
                    ref_round(l),
                )
            };
            (r, c, format!("{a}, {l}"))
        });
    }

    /// In contract (0 <= a <= b, b > 0) against the reference; outside it (the reference
    /// aborts) against opencore, whose behaviour the port keeps.
    #[test]
    fn div_s_vs_ref() {
        diff("div_s", |g| {
            let (mut a, mut b) = (g.i16(), g.i16());
            let inside = g.u64() % 4 != 0;
            if inside {
                (a, b) = (a.saturating_abs(), b.saturating_abs().max(1));
                if a > b {
                    std::mem::swap(&mut a, &mut b);
                }
            }
            let inside = inside || (0 <= a && a <= b && b > 0);
            let c = unsafe {
                if inside {
                    ref_div_s(a, b)
                } else {
                    oc_div_s(a, b)
                }
            };
            (div_s(a, b), c, format!("{a}, {b}"))
        });
    }

    #[test]
    fn extract_vs_ref() {
        diff("extract", |g| {
            let l = g.i32();
            let (mut hi, mut lo) = (0, 0);
            unsafe { ref_L_Extract(l, &mut hi, &mut lo) };
            (l_extract(l), (hi, lo), format!("{l}"))
        });
    }

    #[test]
    fn mpy_mac_32_vs_ref() {
        diff("mpy32", |g| {
            let (x, a, b, c, d) = (
                g.i32(),
                g.i16(),
                g.i16() & 0x7fff,
                g.i16(),
                g.i16() & 0x7fff,
            );
            let r = (
                mpy_32(a, b, c, d),
                mpy_32_16(a, b, c),
                mac_32(x, a, b, c, d),
                mac_32_16(x, a, b, c),
            );
            let cc = unsafe {
                (
                    ref_Mpy_32(a, b, c, d),
                    ref_Mpy_32_16(a, b, c),
                    ref_Mac_32(x, a, b, c, d),
                    ref_Mac_32_16(x, a, b, c),
                )
            };
            (r, cc, format!("{x}, {a}, {b}, {c}, {d}"))
        });
    }
}
