//! The inbox's Ongoing section: the situations going on now, urgent
//! first, then unread, then the latest updated. A storm of alerts must
//! not push Unread off the screen, so the section draws read rows on one
//! line past 3 rows, merges rows with one title past 5, and shows 5 rows
//! with the rest a click away.

use std::collections::HashMap;

use super::{Entry, Listing};
use crate::exchange::Urgency;
use crate::exchange::describe;

/// Past this many rows, a read row is one line.
const SHORT_PAST: usize = 3;

/// Past this many rows, rows with one title merge, and the section
/// shows this many.
const SHOWN: usize = 5;

/// One row of the section.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// One situation, on one line when `short`.
    One { listing: Listing, short: bool },
    /// The situations that share `title`, as `Title × N`, which offers no
    /// choices.
    Merged { title: String, entries: Vec<Entry> },
}

/// The section.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ongoing {
    /// Every situation, in the section's order.
    pub listings: Vec<Listing>,
    /// The rows the section shows, and the rest, behind "Show N more
    /// ongoing".
    pub rows: Vec<Row>,
    pub more: Vec<Row>,
    /// How many situations go on, which the heading counts.
    pub count: usize,
    /// What the section's Mark all read marks: each unread situation.
    pub markable: Vec<String>,
}

impl Ongoing {
    /// The section of `listings`, which are newest first.
    pub fn of(listings: impl Iterator<Item = Listing>) -> Self {
        let mut listings: Vec<Listing> = listings.collect();
        // A stable sort keeps the latest updated first among equals.
        listings.sort_by_key(|listing| {
            let entry = listing.entry();
            (
                entry.exchange.message.urgency != Urgency::Urgent,
                entry.read != Some(false),
            )
        });
        let count = listings.len();
        let titles: Vec<String> = listings
            .iter()
            .map(|listing| describe::title(&listing.entry().exchange))
            .collect();
        let mut sharing: HashMap<&str, usize> = HashMap::new();
        for title in &titles {
            *sharing.entry(title).or_default() += 1;
        }
        let mut rows: Vec<Row> = Vec::new();
        let mut merged_at: HashMap<&str, usize> = HashMap::new();
        for (listing, title) in listings.iter().zip(&titles) {
            if count <= SHOWN || sharing[title.as_str()] == 1 {
                rows.push(Row::One {
                    listing: listing.clone(),
                    short: false,
                });
                continue;
            }
            let entry = listing.entry().clone();
            if let Some(&row) = merged_at.get(title.as_str()) {
                if let Row::Merged { entries, .. } = &mut rows[row] {
                    entries.push(entry);
                }
            } else {
                merged_at.insert(title, rows.len());
                rows.push(Row::Merged {
                    title: title.clone(),
                    entries: vec![entry],
                });
            }
        }
        if rows.len() > SHORT_PAST {
            for row in &mut rows {
                if let Row::One { listing, short } = row {
                    *short = listing.entry().read != Some(false);
                }
            }
        }
        let more = rows.split_off(rows.len().min(SHOWN));
        let markable = listings
            .iter()
            .filter(|listing| listing.entry().read == Some(false))
            .flat_map(Listing::ids)
            .collect();
        Self {
            listings,
            rows,
            more,
            count,
            markable,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exchange::testing::ongoing;

    /// A situation called `title`, updated `minute` minutes past noon.
    fn situation(id: &str, title: &str, minute: u32, read: bool) -> Listing {
        let mut exchange = ongoing(
            id,
            "2026-11-19T11:00:00Z",
            &format!("2026-11-19T12:{minute:02}:00Z"),
        );
        exchange.message.summary = Some(title.to_owned());
        exchange.read = Some(read);
        Listing::of(Entry {
            read: exchange.read,
            exchange,
            sending: None,
            lost: None,
            ending: false,
        })
    }

    /// The exchanges each of `rows` stands for.
    fn ids(rows: &[Row]) -> Vec<Vec<String>> {
        let row = |row: &Row| match row {
            Row::One { listing, .. } => listing.ids(),
            Row::Merged { entries, .. } => entries
                .iter()
                .map(|entry| entry.exchange.id.clone())
                .collect(),
        };
        rows.iter().map(row).collect()
    }

    #[test]
    fn urgent_comes_first_then_unread_then_the_latest() {
        let mut urgent = situation("u", "Disk", 1, true);
        urgent.entries[0].exchange.message.urgency = Urgency::Urgent;
        let section = Ongoing::of(
            [
                situation("a", "A", 5, true),
                situation("b", "B", 4, false),
                urgent,
            ]
            .into_iter(),
        );
        assert_eq!(ids(&section.rows), [["u"], ["b"], ["a"]]);
        assert_eq!(section.count, 3);
        assert_eq!(section.markable, ["b"]);
        assert!(
            section
                .rows
                .iter()
                .all(|row| matches!(row, Row::One { short: false, .. }))
        );
    }

    #[test]
    fn past_three_rows_a_read_row_is_one_line() {
        let section = Ongoing::of(
            [
                situation("a", "A", 5, false),
                situation("b", "B", 4, true),
                situation("c", "C", 3, true),
                situation("d", "D", 2, true),
            ]
            .into_iter(),
        );
        let short: Vec<bool> = section
            .rows
            .iter()
            .map(|row| matches!(row, Row::One { short: true, .. }))
            .collect();
        assert_eq!(short, [false, true, true, true]);
        assert_eq!(section.more, []);
    }

    #[test]
    fn rows_stay_full_when_merging_leaves_three_or_fewer() {
        let mut listings = vec![situation("first", "Other", 59, true)];
        for minute in 0..5 {
            listings.push(situation(&format!("p{minute}"), "Crash", 40 - minute, true));
        }
        let section = Ongoing::of(listings.into_iter());
        assert_eq!(section.rows.len(), 2);
        assert!(matches!(&section.rows[0], Row::One { short: false, .. }));
    }

    #[test]
    fn past_five_rows_one_title_merges_and_the_rest_wait_behind_more() {
        let mut listings = vec![situation("first", "Other", 59, true)];
        for minute in 0..22 {
            listings.push(situation(
                &format!("p{minute}"),
                "KubePodCrashLooping",
                40 - minute,
                true,
            ));
        }
        for (place, id) in ["a", "b", "c", "d", "e"].iter().enumerate() {
            listings.push(situation(id, id, 10 - u32::try_from(place).unwrap(), true));
        }
        let section = Ongoing::of(listings.into_iter());
        assert_eq!(section.count, 28);
        assert!(matches!(
            &section.rows[1],
            Row::Merged { title, entries }
                if title == "KubePodCrashLooping" && entries.len() == 22 && entries[0].exchange.id == "p0"
        ));
        assert_eq!(ids(&section.rows)[2..], [["a"], ["b"], ["c"]]);
        assert_eq!(ids(&section.more), [["d"], ["e"]]);
    }
}
