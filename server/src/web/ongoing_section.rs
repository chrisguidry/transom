//! The inbox's Ongoing section: its order, and the cap that keeps a storm
//! of alerts from pushing Unread off the screen.

use std::collections::HashMap;

use serde_json::Value;

use super::inbox::Row;

/// Past this many rows, a read row in Ongoing is one line.
const ONGOING_FULL: usize = 3;

/// Past this many rows, the rows in Ongoing that share a title merge, and
/// the section shows this many before "Show N more ongoing".
const ONGOING_ROWS: usize = 5;

/// Sorts what is going on as Ongoing lists it: what is urgent first, then
/// what is unread, each newest first, as `going` already is.
pub(super) fn sort(going: &mut [&Value]) {
    going.sort_by_key(|exchange| {
        (
            exchange["message"]["urgency"] != "urgent",
            exchange["read"] != false,
        )
    });
}

/// Ongoing's rows as the section shows them, so that a storm of alerts
/// cannot push Unread off the screen: past 3 rows, each read row is one
/// line, and past 5, the rows that share a title merge into one where the
/// first of them sorts, and the section shows its first 5 rows, then the
/// rest behind "Show N more ongoing".
pub(super) fn cap(mut rows: Vec<Row>) -> (Vec<Row>, Vec<Row>) {
    if rows.len() > ONGOING_FULL {
        for row in rows.iter_mut().filter(|row| !row.unread) {
            row.compact = true;
            row.full = false;
            row.choices.clear();
        }
    }
    if rows.len() <= ONGOING_ROWS {
        return (rows, Vec::new());
    }
    let mut merged: Vec<Vec<Row>> = Vec::new();
    let mut titled: HashMap<String, usize> = HashMap::new();
    for row in rows {
        if let Some(&at) = titled.get(&row.title) {
            merged[at].push(row);
        } else {
            titled.insert(row.title.clone(), merged.len());
            merged.push(vec![row]);
        }
    }
    let mut rows: Vec<Row> = merged.into_iter().map(merge).collect();
    let more = rows.split_off(rows.len().min(ONGOING_ROWS));
    (rows, more)
}

/// One row for `rows`, which share a title: the row itself when it is
/// alone, or a row titled `KubePodCrashLooping × 22` that offers no
/// choices and opens to its members.
fn merge(mut rows: Vec<Row>) -> Row {
    if rows.len() == 1 {
        return rows.remove(0);
    }
    let first = &rows[0];
    Row {
        id: first.id.clone(),
        ids: rows.iter().flat_map(|row| row.ids.clone()).collect(),
        title: format!("{} × {}", first.title, rows.len()),
        excerpt: String::new(),
        pictured: first.pictured.clone(),
        meta: first.meta.clone(),
        when: first.when.clone(),
        unread: rows.iter().any(|row| row.unread),
        full: false,
        badge: first.badge,
        choices: Vec::new(),
        revision: None,
        compact: true,
        situation: None,
        members: rows,
    }
}
