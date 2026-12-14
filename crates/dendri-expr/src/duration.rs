//! Shared TIME literal body for ASL and the IEC frontends.

/// Splits off a duration body immediately after `T#` or `TIME#` and decodes it
/// to signed microseconds. The consumed slice is also returned on invalid input
/// for diagnostics. A fractional term must represent a whole microsecond.
#[must_use]
pub fn scan_duration(source: &str) -> (&str, Option<i64>) {
    let bytes = source.as_bytes();
    let sign_len = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let mut end = sign_len;
    while let Some(&byte) = bytes.get(end) {
        if byte.is_ascii_alphanumeric()
            || byte == b'_'
            || (byte == b'.' && bytes.get(end + 1).is_some_and(u8::is_ascii_digit))
        {
            end += 1;
        } else {
            break;
        }
    }
    let body = source.get(..end).unwrap_or_default();
    let negative = body.starts_with('-');
    let value = body
        .get(sign_len..)
        .and_then(|terms| parse_terms(terms, negative));
    (body, value)
}

fn parse_terms(mut terms: &str, negative: bool) -> Option<i64> {
    if terms.is_empty() {
        return None;
    }
    let mut total = 0i128;
    while !terms.is_empty() {
        let unit_start = terms.find(|c: char| c.is_ascii_alphabetic())?;
        let (amount, suffix) = terms.split_at(unit_start);
        let unit_end = suffix
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(suffix.len());
        let (unit, remaining) = suffix.split_at(unit_end);
        terms = remaining;
        let scale = match unit.to_ascii_lowercase().as_str() {
            "us" => 1,
            "ms" => 1_000,
            "s" => 1_000_000,
            "m" => 60_000_000,
            "h" => 3_600_000_000,
            "d" => 86_400_000_000,
            _ => return None,
        };
        let digits = amount.replace('_', "");
        let term = if let Some((whole, fraction)) = digits.split_once('.') {
            let whole = whole.parse::<i128>().ok()?.checked_mul(scale)?;
            whole.checked_add(fraction_us(fraction, scale)?)?
        } else {
            digits.parse::<i128>().ok()?.checked_mul(scale)?
        };
        total = total.checked_add(term)?;
    }
    i64::try_from(if negative { -total } else { total }).ok()
}

fn fraction_us(digits: &str, scale: i128) -> Option<i128> {
    if digits.is_empty() {
        return None;
    }
    let digits = digits.trim_end_matches('0');
    if digits.is_empty() {
        return Some(0);
    }
    let denominator = 10i128.checked_pow(u32::try_from(digits.len()).ok()?)?;
    let scaled = digits.parse::<i128>().ok()?.checked_mul(scale)?;
    (scaled % denominator == 0).then_some(scaled / denominator)
}
