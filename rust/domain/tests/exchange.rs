//! Exchange rules the shared cases do not cover: format 1, comparing, names and the filter.

#![allow(clippy::unwrap_used)]

use kotsu_domain::filter::{Filter, parse_filter};
use kotsu_domain::merge::{Summary, compare, describe, highest_stamp, merge, summarize};
use kotsu_domain::stamp::ZERO_STAMP;
use kotsu_domain::state::State;
use kotsu_domain::text::name_key;
use serde_json::{Value, json};

fn at(ms: u32) -> String {
    format!("{ms:013}-0000-aaaaaaaa")
}

fn entry(uid: &str, description: &str, ms: u32) -> Value {
    json!({"uid": uid, "date": "2026-11-08", "description": description, "amount": 1250,
           "kind": "expense", "account": "c", "category": null, "recurrence": null,
           "generated": false, "changed_at": at(ms), "installment": null})
}

fn state(entries: Value, tombstones: Value) -> State {
    let file = json!({"app": "kotsu", "format": 2, "categories": [], "recurrences": [],
        "accounts": [{"uid": "c", "name": "nubank", "color": "#fff", "changed_at": at(1)}],
        "entries": entries, "tombstones": tombstones});
    State::from_file(&file).unwrap()
}

#[test]
fn a_format_1_file_reads_as_the_same_state() {
    let old = json!({"app": "kotsu", "formato": 1,
        "contas": [{"uid": "c", "nome": "itaú", "cor": "#fff", "alterado_em": at(1)}],
        "categorias": [{"uid": "g", "nome": "casa", "recorrente": true, "alterado_em": at(2)}],
        "recorrencias": [{"grupo": "s", "dia": 31, "descricao": "aluguel", "valor": 9000,
            "tipo": "despesa", "conta": "c", "categoria": "g", "gerada_ate": "2026-12-01",
            "encerrada": false, "alterado_em": at(3)}],
        "lancamentos": [{"uid": "e", "data": "2026-11-08", "descricao": "venda", "valor": 100,
            "tipo": "receita", "conta": "c", "categoria": null, "recorrencia": "s",
            "gerado": true, "alterado_em": at(4),
            "parcela": {"grupo": "p", "numero": 1, "total": 2}}],
        "lapides": [{"uid": "x", "excluido_em": at(5)}]});
    let new = json!({"app": "kotsu", "format": 2,
        "accounts": [{"uid": "c", "name": "itaú", "color": "#fff", "changed_at": at(1)}],
        "categories": [{"uid": "g", "name": "casa", "recurring": true, "changed_at": at(2)}],
        "recurrences": [{"group": "s", "day": 31, "description": "aluguel", "amount": 9000,
            "kind": "expense", "account": "c", "category": "g",
            "generated_until": "2026-12-01", "ended": false, "changed_at": at(3)}],
        "entries": [{"uid": "e", "date": "2026-11-08", "description": "venda", "amount": 100,
            "kind": "income", "account": "c", "category": null, "recurrence": "s",
            "generated": true, "changed_at": at(4),
            "installment": {"group": "p", "number": 1, "total": 2}}],
        "tombstones": [{"uid": "x", "deleted_at": at(5)}]});
    let found = State::from_file(&old).unwrap();
    assert_eq!(found, State::from_file(&new).unwrap());
    assert_eq!(highest_stamp(&found), at(5));
    assert_eq!(highest_stamp(&State::default()), ZERO_STAMP);
}

#[test]
fn comparing_and_summing_up_a_merge() {
    let here = state(
        json!([entry("a", "bread", 2), entry("b", "tea", 2)]),
        json!([]),
    );
    let there = state(
        json!([entry("a", "cake", 3), entry("d", "milk", 3)]),
        json!([{"uid": "b", "deleted_at": at(4)}]),
    );
    let found = compare(&here, &there);
    let show = |e| describe(e, &here);
    assert!(!found.is_equal());
    assert_eq!(
        found.only_here.iter().map(|e| show(e)).collect::<Vec<_>>(),
        ["08/11/2026 -12,50 tea @nubank"]
    );
    assert_eq!(found.only_there[0].uid, "d");
    assert_eq!(found.different[0].1.movement.description, "cake");
    let joined = merge(&here, &there);
    let expected = Summary {
        added: 1,
        changed: 1,
        removed: 1,
    };
    assert_eq!(summarize(&here, &joined), expected);
    assert_eq!(summarize(&joined, &joined), Summary::default());
    assert!(compare(&joined, &there).is_equal());
}

#[test]
fn names_compare_without_case_but_with_accents() {
    assert_eq!(name_key(" Itaú "), name_key("ITAÚ"));
    assert_eq!(name_key("Straße"), name_key("STRASSE"));
    assert_ne!(name_key("Itaú"), name_key("Itau"));
}

#[test]
fn filters_as_typed() {
    let read = |text| parse_filter(text).unwrap();
    assert_eq!(read("@nubank #home").account.as_deref(), Some("nubank"));
    assert_eq!(read("@nubank #home").category.as_deref(), Some("home"));
    assert_eq!(read("my bank").either.as_deref(), Some("my bank"));
    assert!(read("  ").is_empty() && !read("x").is_empty());
    for (text, message) in [
        ("@a @b", "only one @account in the filter"),
        ("#a #b", "only one #category in the filter"),
        ("@", "missing the account name after @"),
        ("#", "missing the category name after #"),
        (
            "@a b",
            "use @account and #category together, or just a name",
        ),
    ] {
        assert_eq!(parse_filter(text).unwrap_err().to_string(), message);
    }
    assert!(!Filter::default().is_active());
    assert!(
        Filter {
            category_id: Some(1),
            ..Filter::default()
        }
        .is_active()
    );
}

#[test]
fn an_untouched_generated_month_differs_only_if_the_other_side_deleted_it() {
    let generated = |uid: &str, description: &str| {
        let mut entry = entry(uid, description, 2);
        entry["generated"] = true.into();
        entry
    };
    let here = state(
        json!([generated("a", "rent"), generated("b", "gym")]),
        json!([]),
    );
    let quiet = state(json!([generated("b", "sport")]), json!([]));
    let found = compare(&here, &quiet);
    assert!(found.only_here.is_empty() && found.different.is_empty());
    let deleted = state(
        json!([entry("b", "sport", 3)]),
        json!([{"uid": "a", "deleted_at": at(9)}]),
    );
    let found = compare(&here, &deleted);
    assert_eq!((found.only_here.len(), found.different.len()), (1, 1));
    assert_eq!(compare(&deleted, &here).only_there.len(), 1);
}

#[test]
fn same_name_and_same_stamp_keep_the_content_of_the_smallest_uid() {
    let one = |uid: &str, name: &str| {
        let account = json!({"uid": uid, "name": name, "color": "#fff", "changed_at": at(1)});
        State::from_file(&json!({"app": "kotsu", "format": 2, "accounts": [account],
            "categories": [], "recurrences": [], "entries": [], "tombstones": []}))
        .unwrap()
    };
    let (a, b) = (one("1", "Nubank"), one("2", "NUBANK"));
    assert_eq!(merge(&b, &a), a);
    assert_eq!(merge(&a, &b), a);
}

/// Accounts `x` and `y`, each created with its own `uid` on two devices, one series and
/// entries of both, changed or deleted at random moments.
fn random_state(next: &mut impl FnMut(u32) -> u32) -> State {
    let (mut accounts, mut entries, mut series, mut tombstones) = (vec![], vec![], vec![], vec![]);
    for uid in ["a", "b", "c"] {
        let name = if uid == "c" { "y" } else { "x" };
        match next(3) {
            0 => tombstones.push(json!({"uid": uid, "deleted_at": at(next(9) + 1)})),
            // Every device with the account has the same name for this uid.
            _ => accounts.push(
                json!({"uid": uid, "name": name, "color": "#1", "changed_at": at(next(4) + 1)}),
            ),
        }
    }
    accounts.dedup_by_key(|account| account["name"].clone());
    let alive: Vec<Value> = accounts
        .iter()
        .map(|account| account["uid"].clone())
        .collect();
    if !alive.is_empty() {
        let mut account = || alive[next(alive.len() as u32) as usize].clone();
        let (of_series, of_entries) = (account(), [account(), account(), account()]);
        let with_series = next(2) == 0;
        if with_series {
            series.push(
                json!({"group": "g", "day": 5, "description": "rent", "amount": 1,
                "kind": "expense", "account": of_series, "category": null,
                "generated_until": "2026-12-01", "ended": false, "changed_at": at(next(4) + 1)}),
            );
        }
        for (uid, account) in ["e1", "e2", "e3"].into_iter().zip(of_entries) {
            if next(4) == 0 {
                tombstones.push(json!({"uid": uid, "deleted_at": at(next(9) + 1)}));
                continue;
            }
            let mut found = entry(uid, uid, next(9) + 1);
            found["account"] = account;
            if with_series && uid != "e1" {
                found["recurrence"] = json!("g");
            }
            entries.push(found);
        }
    }
    let file = json!({"app": "kotsu", "format": 2, "accounts": accounts, "categories": [],
        "recurrences": series, "entries": entries, "tombstones": tombstones});
    State::from_file(&file).unwrap()
}

/// Whatever each device did, importing twice changes nothing, the order does not matter and
/// the result is a file that any device accepts.
#[test]
fn importing_again_or_the_other_way_round_changes_nothing() {
    let mut seed = 42_u64;
    let mut next = |below: u32| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((seed >> 33) % u64::from(below)) as u32
    };
    for round in 0..3_000 {
        let (here, file) = (random_state(&mut next), random_state(&mut next));
        let once = merge(&here, &file);
        assert_eq!(merge(&once, &file), once, "round {round}: again");
        assert_eq!(merge(&file, &here), once, "round {round}: the other way");
        assert_eq!(merge(&once, &here), once, "round {round}: sent back");
        let mut json = once.to_json();
        json.insert("app".into(), "kotsu".into());
        json.insert("format".into(), 2.into());
        let read = State::from_file(&Value::Object(json)).unwrap();
        assert_eq!(read, once, "round {round}: read back");
    }
}
