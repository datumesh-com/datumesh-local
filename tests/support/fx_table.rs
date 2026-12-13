//! A test-only generator of tables shaped like the ECB's `fx_reference` (piece 3, CONTRACT-piece3-store-batch.md):
//! two keys, `currency` (an ISO 4217 code, string) and `date` (a business day, date), and the value `rate` (a number,
//! the units of the currency per euro). Not a command of the tool.
//!
//! Row `i` is currency `CURRENCIES[i % 30]` on business day `i / 30` from 1999-01-04 (weekends skipped), so the keys
//! of `n` rows are distinct and the rows come date by date, as the ECB's file does. Every value is written in its
//! canonical form (no trailing zeros), so an import normalises nothing. The same `n` gives the same bytes every time.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// The reference rates' currencies (the euro is the base, not among them).
pub const CURRENCIES: [&str; 30] = [
    "AUD", "BGN", "BRL", "CAD", "CHF", "CNY", "CZK", "DKK", "GBP", "HKD", "HUF", "IDR", "ILS", "INR", "ISK", "JPY",
    "KRW", "MXN", "MYR", "NOK", "NZD", "PHP", "PLN", "RON", "SEK", "SGD", "THB", "TRY", "USD", "ZAR",
];

/// A rough rate per euro of each currency, in millionths, around which the values move.
const BASE: [u64; 30] = [
    1_600_000,
    1_955_830,
    5_400_000,
    1_450_000,
    940_000,
    7_800_000,
    25_000_000,
    7_460_000,
    850_000,
    8_400_000,
    390_000_000,
    17_000_000_000,
    3_900_000,
    90_000_000,
    150_000_000,
    160_000_000,
    1_450_000_000,
    18_500_000,
    4_900_000,
    11_500_000,
    1_800_000,
    61_000_000,
    4_300_000,
    4_970_000,
    11_300_000,
    1_450_000,
    38_000_000,
    35_000_000,
    1_080_000,
    20_000_000,
];

/// The number of currencies a day.
pub const PER_DAY: usize = CURRENCIES.len();

/// Business day `d` from 1999-01-04 (a Monday), as `YYYY-MM-DD`.
pub fn business_day(d: usize) -> String {
    let days = (d / 5) * 7 + d % 5;
    civil(days_from_civil(1999, 1, 4) + days as i64)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil(z: i64) -> String {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Millionths as a canonical decimal: no trailing zeros, no trailing point.
fn decimal(millionths: u64) -> String {
    let text = format!("{}.{:06}", millionths / 1_000_000, millionths % 1_000_000);
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Row `i`: (currency, date, rate), with the rate moved by `bump` millionths (0 for the plain table).
pub fn row(i: usize, bump: u64) -> (String, String, String) {
    let c = i % PER_DAY;
    let base = BASE[c];
    // Within +-0.5 % of the base, varying day by day.
    let span = (base / 100).max(2);
    let step = ((i as u64).wrapping_mul(7919) + c as u64 * 104_729) % span;
    let rate = base - span / 2 + step + bump;
    (CURRENCIES[c].to_string(), business_day(i / PER_DAY), decimal(rate))
}

/// The CSV text of `n` rows (header `currency,date,rate`); the rows in `changed` get another value.
pub fn fx_csv(n: usize, changed: &[usize]) -> String {
    let mut text = String::with_capacity(n * 24 + 32);
    text.push_str("currency,date,rate\n");
    for i in 0..n {
        let (c, d, r) = row(i, if changed.contains(&i) { 1_000 } else { 0 });
        text.push_str(&format!("{c},{d},{r}\n"));
    }
    text
}

/// Writes `fx_csv(n, changed)` to `dir/name` and returns its path.
pub fn write_fx_csv(dir: &Path, name: &str, n: usize, changed: &[usize]) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, fx_csv(n, changed)).unwrap();
    p
}

#[cfg(test)]
mod generator {
    use super::*;

    #[test]
    fn the_generator_gives_distinct_keys_canonical_values_and_real_dates() {
        assert_eq!(business_day(0), "1999-01-04");
        assert_eq!(business_day(4), "1999-01-08");
        assert_eq!(business_day(5), "1999-01-11", "the weekend skipped");
        assert_eq!(business_day(259), "1999-12-31");
        assert_eq!(business_day(260), "2000-01-03");
        let n = 25_000;
        let mut keys = std::collections::BTreeSet::new();
        for i in 0..n {
            let (c, d, r) = row(i, 0);
            assert!(keys.insert((c, d)), "row {i}: distinct keys");
            let canonical = !r.ends_with('.') && !r.starts_with('-') && !(r.contains('.') && r.ends_with('0'));
            assert!(canonical, "row {i}: canonical {r}");
        }
        assert_eq!(fx_csv(10, &[]), fx_csv(10, &[]), "the same bytes every time");
        assert_ne!(row(3, 0).2, row(3, 1_000).2, "a changed row has another value");
    }
}
