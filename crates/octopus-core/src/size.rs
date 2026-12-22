//! Sizes as people type them and as they are shown.
//!
//! Sizes are binary (GiB) but written "GB", the way Windows does it.

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const MIB: u64 = 1 << 20;
pub const GIB: u64 = 1 << 30;
const TIB: u64 = 1 << 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SizeSpec {
    Bytes(u64),
    /// Percentage of the free space where the partition is created.
    Percent(u8),
    Rest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum SizeError {
    #[error("the size is empty")]
    Empty,
    #[error("not a number")]
    NotANumber,
    #[error("the size is zero")]
    Zero,
    #[error("a percentage is a whole number from 1 to 100")]
    PercentOutOfRange,
    #[error("unknown or missing unit")]
    UnknownUnit,
}

/// Reads "4G", "1,5 GB", "50%" or "resto".
pub fn parse_size(input: &str) -> Result<SizeSpec, SizeError> {
    let text = input.trim().to_lowercase();
    if text.is_empty() {
        return Err(SizeError::Empty);
    }
    if text == "resto" {
        return Ok(SizeSpec::Rest);
    }
    let split = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let number: f64 = number
        .replace(',', ".")
        .parse()
        .map_err(|_| SizeError::NotANumber)?;
    let unit = match unit.trim() {
        "%" => {
            if !(1.0..=100.0).contains(&number) || number.fract() != 0.0 {
                return Err(SizeError::PercentOutOfRange);
            }
            return Ok(SizeSpec::Percent(number as u8));
        }
        "m" | "mb" => MIB,
        "g" | "gb" => GIB,
        "t" | "tb" => TIB,
        _ => return Err(SizeError::UnknownUnit),
    };
    let bytes = number * unit as f64;
    if bytes >= u64::MAX as f64 {
        return Err(SizeError::NotANumber);
    }
    if bytes < 1.0 {
        return Err(SizeError::Zero);
    }
    Ok(SizeSpec::Bytes(bytes as u64))
}

/// Megabytes below 1 GiB, otherwise gigabytes with at most one decimal.
pub fn format_size(bytes: u64) -> String {
    if bytes < GIB {
        return format!("{} MB", (bytes as f64 / MIB as f64).round());
    }
    let tenths = (bytes as f64 / GIB as f64 * 10.0).round() as u64;
    match tenths % 10 {
        0 => format!("{} GB", tenths / 10),
        decimal => format!("{},{decimal} GB", tenths / 10),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sizes() {
        assert_eq!(parse_size("4G"), Ok(SizeSpec::Bytes(4_294_967_296)));
        assert_eq!(parse_size("1,5 GB"), Ok(SizeSpec::Bytes(1_610_612_736)));
        assert_eq!(parse_size("1.5g"), Ok(SizeSpec::Bytes(1_610_612_736)));
        assert_eq!(parse_size("512M"), Ok(SizeSpec::Bytes(536_870_912)));
        assert_eq!(parse_size("50%"), Ok(SizeSpec::Percent(50)));
        assert_eq!(parse_size("resto"), Ok(SizeSpec::Rest));
    }

    #[test]
    fn rejects_bad_sizes() {
        assert_eq!(parse_size("  "), Err(SizeError::Empty));
        assert_eq!(parse_size("0G"), Err(SizeError::Zero));
        assert_eq!(parse_size("-1G"), Err(SizeError::NotANumber));
        assert_eq!(parse_size("120%"), Err(SizeError::PercentOutOfRange));
        assert_eq!(parse_size("4X"), Err(SizeError::UnknownUnit));
        assert_eq!(parse_size("4"), Err(SizeError::UnknownUnit)); // a bare number is ambiguous
        assert_eq!(parse_size("infG"), Err(SizeError::NotANumber));
        assert_eq!(
            parse_size("99999999999999999999T"),
            Err(SizeError::NotANumber)
        );
    }

    #[test]
    fn formats_like_windows() {
        assert_eq!(format_size(200 * MIB), "200 MB");
        assert_eq!(format_size(4 * GIB), "4 GB");
        assert_eq!(format_size(1_953_525_168 * 512), "931,5 GB");
    }
}
