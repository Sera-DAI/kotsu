//! The cases shared with the Python and Android versions (`vectors/*.json`).

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;

use chrono::NaiveDate;
use kotsu_domain::month::{Month, installment_date, month_uid};
use kotsu_domain::state::State;
use kotsu_domain::{currency, line, merge, stamp};
use serde_json::Value;

fn load(name: &str) -> Value {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vectors");
    serde_json::from_str(&fs::read_to_string(folder.join(name)).unwrap()).unwrap()
}

/// The cases of a list, which must not be empty: an empty loop would pass without testing.
fn cases(list: &Value) -> &Vec<Value> {
    let list = list.as_array().unwrap();
    assert!(!list.is_empty());
    list
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn number(value: &Value) -> u32 {
    value.as_u64().unwrap().try_into().unwrap()
}

fn date(value: &Value) -> NaiveDate {
    text(value).parse().unwrap()
}

fn month(case: &Value) -> Month {
    Month::new(
        case["year"].as_i64().unwrap() as i32,
        number(&case["month"]),
    )
    .unwrap()
}

#[test]
fn currency_cases() {
    for case in cases(&load("currency.json")) {
        let cents = case["cents"].as_i64().unwrap();
        assert_eq!(currency::format_cents(cents), text(&case["text"]));
    }
}

#[test]
fn date_cases() {
    let file = load("dates.json");
    for case in cases(&file["installments"]) {
        let found = installment_date(date(&case["first"]), number(&case["index"]));
        assert_eq!(found, Some(date(&case["date"])), "{case}");
    }
    for case in cases(&file["recurrence"]) {
        let found = month(case).date(number(&case["day"]));
        assert_eq!(found, Some(date(&case["date"])), "{case}");
    }
    for case in cases(&file["month_uid"]) {
        assert_eq!(
            month_uid(text(&case["group"]), month(case)),
            text(&case["uid"])
        );
    }
}

#[test]
fn stamp_cases() {
    for case in cases(&load("stamp.json")) {
        let now = case["now_ms"].as_u64().unwrap();
        let found = stamp::stamp(now, text(&case["last"]), text(&case["replica"]));
        assert_eq!(found.as_deref(), case["stamp"].as_str(), "{case}");
    }
}

#[test]
fn line_cases() {
    for case in cases(&load("line.json")) {
        let found = line::parse(text(&case["line"]), date(&case["today"]));
        let Some(expected) = case.get("expected") else {
            assert_eq!(
                found.unwrap_err().to_string(),
                text(&case["error"]),
                "{case}"
            );
            continue;
        };
        let found = found.unwrap();
        assert_eq!(found.amount, expected["amount"].as_i64().unwrap(), "{case}");
        assert_eq!(found.kind.as_str(), expected["kind"], "{case}");
        assert_eq!(found.description, text(&expected["description"]), "{case}");
        assert_eq!(found.date, date(&expected["date"]), "{case}");
        assert_eq!(
            found.category.as_deref(),
            expected["category"].as_str(),
            "{case}"
        );
        assert_eq!(
            found.account.as_deref(),
            expected["account"].as_str(),
            "{case}"
        );
        assert_eq!(
            found.installments,
            number(&expected["installments"]),
            "{case}"
        );
        assert_eq!(
            found.has_date,
            expected["has_date"].as_bool().unwrap(),
            "{case}"
        );
    }
}

#[test]
fn merge_cases() {
    for case in cases(&load("merge.json")) {
        let name = text(&case["name"]);
        let read = |side: &str| State::from_file(&case[side]).unwrap();
        let (a, b) = (read("a"), read("b"));
        assert_eq!(merge::check_code(&a), text(&case["code_a"]), "{name}");
        assert_eq!(merge::check_code(&b), text(&case["code_b"]), "{name}");
        let joined = merge::merge(&a, &b);
        assert_eq!(Value::Object(joined.to_json()), case["expected"], "{name}");
        let form = merge::canonical_form(&joined);
        assert_eq!(form, text(&case["expected_canonical_form"]), "{name}");
        assert_eq!(
            merge::check_code(&joined),
            text(&case["expected_code"]),
            "{name}"
        );
        // Any order gives the same, and joining again changes nothing.
        assert_eq!(merge::merge(&b, &a), joined, "{name}");
        assert_eq!(merge::merge(&joined, &b), joined, "{name}");
    }
}

#[test]
fn invalid_cases() {
    for case in cases(&load("invalid.json")) {
        let found = State::from_file(&case["file"]).unwrap_err().to_string();
        assert_eq!(found, text(&case["error"]), "{}", case["name"]);
    }
}
