//! What the shared cases do not cover: limits, months to generate and the pure layer.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;

use chrono::NaiveDate;
use kotsu_domain::Kind;
use kotsu_domain::line::{self, MAX_AMOUNT};
use kotsu_domain::month::{Month, installment_date, months_to_generate};
use kotsu_domain::stamp::{ZERO_STAMP, is_stamp, stamp};

fn day(text: &str) -> NaiveDate {
    text.parse().unwrap()
}

#[test]
fn an_amount_that_does_not_fit_is_refused_without_a_crash() {
    let today = day("2026-12-25");
    for amount in [
        "9".repeat(11),
        "9".repeat(17),
        "9".repeat(19),
        "9".repeat(400),
    ] {
        let error = line::parse(&format!("{amount} house @b 120x"), today).unwrap_err();
        assert!(error.to_string().starts_with("unreadable amount: 999"));
    }
    let largest = format!("{},{:02} house @b 120x", MAX_AMOUNT / 100, MAX_AMOUNT % 100);
    assert_eq!(
        line::parse(&largest, today).unwrap().total(),
        MAX_AMOUNT * 120
    );
    let above = MAX_AMOUNT + 1;
    let above = format!("{},{:02} house @b", above / 100, above % 100);
    let error = line::parse(&above, today).unwrap_err();
    assert!(error.to_string().starts_with("unreadable amount: "));
    let count = format!("12 a @b {}x", "9".repeat(400));
    let error = line::parse(&count, today).unwrap_err();
    assert_eq!(error.to_string(), "installments go from 2x to 120x");
}

#[test]
fn dates_stay_within_four_digit_years() {
    let today = day("2026-12-25");
    let error = line::parse("12 a @b 01/01/0000", today).unwrap_err();
    assert_eq!(error.to_string(), "impossible date: 01/01/0000");
    assert_eq!(installment_date(day("9999-12-31"), 1), None);
    assert_eq!(Month::new(2026, 13), None);
    assert_eq!(Month::new(2026, 2).unwrap().date(0), None);
    assert_eq!(Month::new(2026, 2).unwrap().date(32), None);
}

#[test]
fn months_to_generate_only_moves_forward() {
    let month = |y, m| Month::new(y, m).unwrap();
    let found = months_to_generate(month(2026, 11), month(2027, 2));
    assert_eq!(found, [month(2026, 12), month(2027, 1), month(2027, 2)]);
    assert!(months_to_generate(month(2026, 11), month(2026, 11)).is_empty());
    assert!(months_to_generate(month(2026, 11), month(2026, 1)).is_empty());
}

#[test]
fn a_built_line_reads_back_as_the_same_entry() {
    let date = day("2026-11-03");
    let text = line::build(
        123_456,
        Kind::Income,
        "big sale",
        "itaú",
        Some("work"),
        Some(date),
    );
    assert_eq!(text, "+1.234,56 big sale #work @itaú 03/11/2026");
    let read = line::parse(&text, day("2026-12-25")).unwrap();
    assert_eq!(
        (read.amount, read.kind, read.date),
        (123_456, Kind::Income, date)
    );
    assert_eq!(read.description, "big sale");
    let bare = line::build(1200, Kind::Expense, "", "b", None, None);
    assert_eq!(bare, "12,00 @b");
}

#[test]
fn only_a_real_stamp_is_accepted() {
    assert!(is_stamp(ZERO_STAMP));
    for bad in [
        "",
        "1-2-3",
        "0000000000000-0000-0000000G",
        "0000000000000_0000-00000000",
    ] {
        assert!(!is_stamp(bad));
        assert_eq!(stamp(1, bad, "ab12cd34"), None);
    }
}

/// The layer rule (AGENTS.md): the domain touches no file, process, network or clock.
#[test]
fn the_domain_does_no_io() {
    const FORBIDDEN: [&str; 8] = [
        "std::fs",
        "std::io",
        "std::env",
        "std::process",
        "std::net",
        "std::path",
        "std::time",
        "std::{",
    ];
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut read = 0;
    for file in fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        let source = fs::read_to_string(&path).unwrap();
        for name in FORBIDDEN {
            assert!(!source.contains(name), "{name} in {}", path.display());
        }
        read += 1;
    }
    assert!(read > 0);
}

#[test]
fn a_stamp_never_grows_into_something_that_is_not_one() {
    let last = "9999999999999-9999-ab12cd34";
    assert_eq!(stamp(1, last, "ab12cd34"), None);
    assert_eq!(stamp(u64::MAX, ZERO_STAMP, "ab12cd34"), None);
}
