//! Local weekday and hour of the UTC hours, and the text of the section. All data is invented.

use jiff::tz::{Offset, TimeZone};

use super::*;

/// 2026-11-30T20:00:00Z, a Monday.
const MONDAY_20: u64 = 1_796_068_800;

fn hour(start: u64, requests: u64, cost_usd: Option<f64>) -> HourRow {
    HourRow {
        start,
        requests,
        tokens: 0,
        cost_usd,
    }
}

/// (weekday from Monday, hour, requests) of each cell with activity.
fn active(grid: &Grid) -> Vec<(usize, usize, u64)> {
    let mut cells = Vec::new();
    for (day, row) in grid.iter().enumerate() {
        for (h, cell) in row.iter().enumerate() {
            if cell.requests > 0 {
                cells.push((day, h, cell.requests));
            }
        }
    }
    cells
}

fn text(hours: &[HourRow], zone: &TimeZone) -> String {
    let mut out = String::new();
    section(&mut out, hours, zone);
    out
}

#[test]
fn the_local_time_of_the_start_selects_the_cell() {
    let hours = [hour(MONDAY_20, 2, Some(0.5))];
    assert_eq!(active(&grid(&hours, &TimeZone::UTC)), [(0, 20, 2)]);
    let east = TimeZone::fixed(Offset::constant(7));
    // Tuesday 03:00.
    let grid = grid(&hours, &east);
    assert_eq!(active(&grid), [(1, 3, 2)]);
    assert_eq!(grid[1][3].cost_usd, Some(0.5));
}

#[test]
fn summer_time_follows_the_zone_rule() {
    let zone = TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap();
    let hours = [
        // 2026-03-08 06:00Z and 07:00Z: the local clock goes from 02:00 to 03:00.
        hour(1_772_949_600, 1, None),
        hour(1_772_953_200, 2, None),
        // 2026-11-01 05:00Z and 06:00Z: 01:00 comes two times.
        hour(1_793_509_200, 4, None),
        hour(1_793_512_800, 8, None),
    ];
    assert_eq!(
        active(&grid(&hours, &zone)),
        [(6, 1, 13), (6, 3, 2)],
        "Sunday"
    );
}

#[test]
fn a_cell_adds_its_hours_and_a_time_out_of_range_is_left_out() {
    let week = 7 * 86_400;
    let hours = [
        hour(MONDAY_20 - week, 1, None),
        hour(MONDAY_20, 2, Some(0.5)),
        hour(u64::MAX, 4, None),
    ];
    let grid = grid(&hours, &TimeZone::UTC);
    assert_eq!(active(&grid), [(0, 20, 3)]);
    assert_eq!(grid[0][20].cost_usd, Some(0.5));
}

#[test]
fn the_text_shows_the_cost_as_intensity() {
    let hours = [
        // Monday 00:00 has a small cost, Monday 01:00 the largest cost.
        hour(MONDAY_20 - 20 * 3600, 7, Some(1.0)),
        hour(MONDAY_20 - 19 * 3600, 1, Some(9.0)),
        // Monday 02:00 has a middle cost, Monday 03:00 no cost.
        hour(MONDAY_20 - 18 * 3600, 1, Some(5.0)),
        hour(MONDAY_20 - 17 * 3600, 1, None),
    ];
    let text = text(&hours, &TimeZone::UTC);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[1], "activity by weekday and hour, local time (UTC)");
    assert_eq!(
        lines[2],
        "    00 01 02 03 04 05 06 07 08 09 10 11 12 13 14 15 16 17 18 19 20 21 22 23  \
         requests          cost"
    );
    let blank = " ".repeat(60);
    assert_eq!(
        lines[3],
        format!("Mon  .  @  +  .{blank}        10      $15.0000")
    );
    let empty = " ".repeat(72);
    assert_eq!(lines[4], format!("Tue{empty}         0             -"));
    assert_eq!(
        lines[10],
        "intensity: cost of one cell, scale \" .:-=+*#%@\" (blank: no activity, @: the largest)"
    );
    assert!(text.is_ascii(), "{text}");
}

#[test]
fn without_a_cost_the_requests_set_the_intensity() {
    let hours = [hour(MONDAY_20, 18, None), hour(MONDAY_20 + 3600, 2, None)];
    let text = text(&hours, &TimeZone::UTC);
    assert!(text.contains("intensity: requests of one cell"), "{text}");
    let monday = text.lines().find(|l| l.starts_with("Mon")).unwrap();
    // The columns of the hours 20 and 21.
    assert_eq!(&monday[63..69], "  @  .", "{monday}");
}

#[test]
fn the_five_busiest_hours_have_the_most_requests() {
    let hours: Vec<HourRow> = (0..7)
        .map(|n| hour(MONDAY_20 - 20 * 3600 + n * 3600, n + 1, Some(0.5)))
        .collect();
    let text = text(&hours, &TimeZone::UTC);
    let (_, busiest) = text.split_once("busiest hours:\n").unwrap();
    let rows: Vec<Vec<&str>> = busiest
        .lines()
        .skip(1)
        .map(|l| l.split_whitespace().collect())
        .collect();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0], ["Mon", "06:00", "7", "$0.5000"]);
    assert_eq!(rows[4], ["Mon", "02:00", "3", "$0.5000"]);
}

#[test]
fn no_hours_give_no_section() {
    assert_eq!(text(&[], &TimeZone::UTC), "");
}
