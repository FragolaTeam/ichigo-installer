//! Version ordering shared by every module that compares release versions (the games' `5.4.0`).

use std::cmp::Ordering;

/// Compare dotted versions numerically (`5.4.9` < `5.4.10`). Components that are not
/// numbers fall back to text comparison, and missing components count as zero.
///
/// Not semver: there is no pre-release or build-metadata syntax, and `1.0` equals `1.0.0`.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let mut left = a.trim().split('.');
    let mut right = b.trim().split('.');
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (l, r) => {
                let (l, r) = (l.unwrap_or("0"), r.unwrap_or("0"));
                let ordering = match (l.parse::<u64>(), r.parse::<u64>()) {
                    (Ok(l), Ok(r)) => l.cmp(&r),
                    _ => l.cmp(r),
                };
                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn components_compare_numerically_and_missing_ones_are_zero() {
        assert_eq!(compare_versions("5.4.9", "5.4.10"), Ordering::Less);
        assert_eq!(compare_versions("7.10.0", "7.2.0"), Ordering::Greater);
        assert_eq!(compare_versions("1.0", "1.0.0"), Ordering::Equal);
        assert_eq!(compare_versions(" 1.2 ", "1.2"), Ordering::Equal);
    }
}
